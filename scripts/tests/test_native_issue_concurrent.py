"""B8.1: deterministic request and Kit transcripts, without sockets, psql or windows."""
import io
import json
import os
import sys
import traceback
import unittest
from contextlib import contextmanager, nullcontext
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_database import LOCAL
from test_native_task_scripts import TASK, OTHER, REQUEST

scenario = import_module("native-issue-concurrent")
create = scenario.create
SPACE = "019b2be7-1234-7000-8000-0123456789ae"
PATH = f"/api/v1/spaces/{SPACE}/issue-requests/{REQUEST}"
BODY = json.dumps(dict(title=create.TITLE, status="todo")).encode()
ISSUE = dict(id=TASK, space_id=SPACE, title=create.TITLE, key="ЗАП-1", status="todo")
UPSTREAM = "127.0.0.1:49152"


class RequestLockTests(unittest.TestCase):
    def test_missing_or_invalid_database_fails_before_any_launch(self):
        for config in ({}, {"TEST_DATABASE_URL": ""}, {"TEST_DATABASE_URL": LOCAL.replace("_test", "")}):
            with self.subTest(config=config), patch.dict(os.environ, config, clear=True), \
                    patch.object(scenario.duo, "pinned_client") as pin, \
                    patch.object(scenario.smoke, "isolated_server") as server:
                with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL"):
                    scenario.main()
                pin.assert_not_called()
                server.assert_not_called()

    def test_invalid_ids_never_reach_sql(self):
        for ids in (("invalid", OTHER, REQUEST), (SPACE, "invalid", REQUEST), (SPACE, OTHER, REQUEST + "'")):
            with self.subTest(ids=ids), patch.object(scenario.subprocess, "Popen") as spawn:
                with self.assertRaisesRegex(RuntimeError, "canonical UUID"), scenario.hold_request(*ids, {}):
                    self.fail("invalid request reached server")
                spawn.assert_not_called()

    def setUp(self):
        self.pg = Mock(returncode=0)
        self.pg.stdout = io.StringIO("1\n[]\n[17]\n[17,25]\n")
        self.pg.stdin = io.StringIO()
        self.proof = {}

    @contextmanager
    def locked(self):
        with patch.dict(os.environ, dict(TEST_DATABASE_URL=LOCAL, PGSERVICE="unsafe", PGHOSTADDR="192.0.2.1")), \
                patch.object(scenario.subprocess, "Popen", return_value=nullcontext(self.pg)) as spawn, \
                patch.object(scenario.select, "select", return_value=([self.pg.stdout], [], [])) as ready, \
                patch.object(scenario.time, "sleep"), scenario.hold_request(SPACE, OTHER, REQUEST, self.proof):
            self.assertEqual(spawn.call_args.args[0][-2:], ["-d", LOCAL])
            self.assertFalse(any(k.startswith("PG") for k in spawn.call_args.kwargs["env"]))
            self.assertEqual(ready.call_count, 1)
            self.assertIn(f"pg_advisory_xact_lock(hashtextextended('issue-create:{SPACE}:{OTHER}:{REQUEST}', 0))",
                          self.pg.stdin.getvalue())
            yield ready

    def test_lock_is_acquired_before_send_and_released_after_two_matching_waiters(self):
        with self.locked() as ready:
            self.pg.communicate.assert_not_called()
            self.assertNotIn("pg_locks", self.pg.stdin.getvalue())
        self.assertEqual(ready.call_count, 4)
        self.assertEqual(self.proof["backend_pids"], [17, 25])
        query = self.pg.stdin.getvalue()
        self.assertIn("USING (locktype,database,classid,objid,objsubid)", query)
        self.assertIn("h.pid = pg_backend_pid() AND h.granted AND h.locktype = 'advisory'", query)
        self.assertIn("NOT w.granted AND w.mode = 'ExclusiveLock'", query)
        self.pg.communicate.assert_called_once_with("ROLLBACK;\n", timeout=2)

    def test_wrong_waiter_count_eof_or_timeout_cannot_claim_overlap(self):
        for output in ("", "[17]\n", "[17,17]\n", "[17,25,47]\n", "timeout"):
            self.pg.stdout = io.StringIO("1\n" + output)
            self.pg.communicate.reset_mock()
            with self.subTest(output=output), self.assertRaises(RuntimeError), self.locked() as ready:
                if output == "timeout":
                    ready.return_value = ([], [], [])
            self.assertNotIn("backend_pids", self.proof)
            self.pg.communicate.assert_called_once_with("ROLLBACK;\n", timeout=2)

    def test_upstream_error_rolls_back_immediately(self):
        with self.assertRaises(OSError), self.locked():
            raise OSError("upstream closed")
        self.pg.communicate.assert_called_once_with("ROLLBACK;\n", timeout=2)

    def test_stalled_release_kills_and_reaps_psql_without_logging_database_url(self):
        self.pg.communicate.side_effect = [scenario.subprocess.TimeoutExpired(["psql", "-d", LOCAL], 2), None]
        with self.assertRaisesRegex(RuntimeError, "release task request lock") as raised, self.locked():
            pass
        self.assertNotIn(LOCAL, "".join(traceback.format_exception(raised.exception)))
        self.pg.kill.assert_called_once_with()
        self.assertEqual(self.pg.communicate.call_args_list, [call("ROLLBACK;\n", timeout=2), call()])

    def test_nonzero_psql_exit_is_not_a_successful_release(self):
        self.pg.returncode = 3
        with self.assertRaisesRegex(RuntimeError, "lock failed"), self.locked():
            pass
        self.pg.communicate.assert_called_once_with("ROLLBACK;\n", timeout=2)


class ConcurrentProxyTests(unittest.TestCase):
    def setUp(self):
        self.proof = {}
        self.headers = {"Content-Length": str(len(BODY)), "Content-Type": "application/json"}

    def send(self, path=PATH, body=BODY):
        return scenario.forward_put(UPSTREAM, path, body, self.headers, space=SPACE, actor=OTHER, proof=self.proof)

    def connection(self, status, issue=ISSUE):
        conn = Mock()
        response = conn.getresponse.return_value
        response.status = status
        response.read.return_value = json.dumps(issue).encode()
        return conn

    def test_both_puts_precede_release_and_reads_in_either_winner_order_then_one_ui_retry(self):
        for statuses in ([201, 200], [200, 201]):
            self.proof = {}
            connections = [self.connection(s) for s in statuses + [200]]

            @contextmanager
            def lock(space, actor, request, proof):
                self.assertEqual((space, actor, request), (SPACE, OTHER, REQUEST))
                yield
                for conn in connections[:2]:
                    conn.request.assert_called_once_with("PUT", PATH, BODY, self.headers)
                    conn.getresponse.assert_not_called()

            with self.subTest(statuses=statuses), patch.object(scenario, "hold_request", new=lock), \
                    patch.object(scenario.http.client, "HTTPConnection", side_effect=connections) as open_conn:
                response, data = self.send()
                self.assertEqual(response.status, 201)
                self.assertEqual(json.loads(data), ISSUE)
                self.assertEqual(self.proof["statuses"], statuses)
                with self.assertRaisesRegex(RuntimeError, "Unexpected task retry"):
                    # Client must wait for the lost response and use the button.
                    with patch.object(scenario.http.client, "HTTPConnection"):
                        self.send()
                self.proof["lost"] = {}
                response, data = self.send()
                self.assertEqual(response.status, 200)
                self.assertEqual(json.loads(data), ISSUE)
                self.assertEqual(self.proof["retry_status"], 200)
                self.assertEqual(open_conn.call_args_list, [call(UPSTREAM, timeout=5)] * 3)
                for conn in connections:
                    conn.request.assert_called_once_with("PUT", PATH, BODY, self.headers)
                    conn.close.assert_called_once_with()

    def test_wrong_status_uuid_key_space_or_other_fields_reject_pair(self):
        for a, b, issue in [(201, 201, ISSUE), (200, 200, ISSUE), (201, 403, ISSUE),
                            (201, 200, dict(ISSUE, id=OTHER)), (200, 201, dict(ISSUE, title="different")),
                            (201, 200, dict(ISSUE, key="ЗАП-2")), (201, 200, dict(ISSUE, space_id=OTHER))]:
            self.proof = {}
            conns = [self.connection(a), self.connection(b, issue)]
            with self.subTest(a=a, b=b, issue=issue), patch.object(scenario, "hold_request", return_value=nullcontext()), \
                    patch.object(scenario.http.client, "HTTPConnection", side_effect=conns):
                with self.assertRaises(RuntimeError):
                    self.send()
                self.assertNotIn("issue", self.proof)
                for conn in conns:
                    conn.close.assert_called_once_with()

    def test_reject_changed_or_extra_retry_and_non_matching_reply(self):
        with patch.object(scenario, "hold_request", return_value=nullcontext()), \
                patch.object(scenario.http.client, "HTTPConnection",
                             side_effect=[self.connection(201), self.connection(200)]):
            self.send()
        self.proof["lost"] = {}
        with patch.object(scenario.http.client, "HTTPConnection") as conn:
            for path, body in ((PATH.replace(SPACE, OTHER), BODY), (PATH.replace(REQUEST, OTHER), BODY),
                               (PATH + "/extra", BODY), (PATH, BODY + b" ")):
                with self.subTest(path=path), self.assertRaises(RuntimeError):
                    self.send(path, body)
            conn.return_value.request.assert_not_called()
        for response in (self.connection(201), self.connection(403), self.connection(200, dict(ISSUE, id=OTHER))):
            with patch.object(scenario.http.client, "HTTPConnection", return_value=response), \
                    self.assertRaisesRegex(RuntimeError, "UI retry"):
                self.send()
        self.proof["retry_status"] = 200
        with patch.object(scenario.http.client, "HTTPConnection") as conn, self.assertRaises(RuntimeError):
            self.send()
        conn.return_value.request.assert_not_called()

    def test_proxy_keeps_only_client_attempts_truncates_created_and_reports_handler_failure(self):
        server = Mock(server_port=49153)
        fault = RuntimeError("lock failed")
        handler = Mock(side_effect=[(Mock(status=201), json.dumps(ISSUE).encode()),
                                    (Mock(status=200), json.dumps(ISSUE).encode()), fault])
        with patch.object(create, "ThreadingHTTPServer", return_value=nullcontext(server)) as start, \
                patch.object(create.threading, "Thread") as thread, self.assertRaises(RuntimeError) as raised:
            with create.dropping_proxy(UPSTREAM, concurrent=handler) as (_, attempts):
                for status in (201, 200, 502):
                    req = SimpleNamespace(headers=self.headers, command="PUT", path=PATH, rfile=io.BytesIO(BODY),
                                          wfile=io.BytesIO(), send_response=Mock(), send_header=Mock(),
                                          end_headers=Mock(), send_error=Mock())
                    start.call_args.args[1].forward(req)
                    if status == 502:
                        req.send_error.assert_called_once_with(502)
                    else:
                        self.assertEqual(req.wfile.getvalue(), b"{" if status == 201 else json.dumps(ISSUE).encode())
                create.assert_retry(attempts, SPACE, ISSUE)
        self.assertIs(raised.exception.__cause__, fault)
        self.assertFalse(server.daemon_threads)
        thread.return_value.join.assert_called_once_with()


class ConcurrentObservationTests(unittest.TestCase):
    def test_reject_extra_edits_duplicates_missing_request_wrong_selection_and_reopened_history(self):
        page = dict(id="page", space_id=SPACE, revision=0)
        state = dict(selection=dict(start=0, end=4, reversed=False), can_undo=False, can_redo=False)
        proof = dict(issue=ISSUE)
        for phase, delta, count in (("selected", 0, 0), ("lost", 0, 1), ("linked", 1, 2),
                                    ("undone", 2, 2), ("redone", 3, 2), ("reopened", 3, 2)):
            snapshot = dict(page=dict(page, revision=len(create.NOTE) + delta), update=[1])
            issues = [ISSUE] if count else []
            attempts = [None] * count

            def record(saved=snapshot, tasks=issues, owner=state, requests=attempts):
                api = Mock(side_effect=[saved, tasks])
                scenario.record(phase, owner, state, api, page, requests, proof)

            with self.subTest(phase=phase):
                with self.assertRaises(RuntimeError):
                    record(saved=dict(snapshot, page=dict(page, revision=999)))
                with self.assertRaises(RuntimeError):
                    record(tasks=issues + [ISSUE])
                with self.assertRaises(RuntimeError):
                    record(requests=attempts + [None])
                if phase in ("lost", "reopened"):
                    with self.assertRaises(RuntimeError):
                        record(saved=dict(snapshot, update=[2]))
                if phase == "selected":
                    with self.assertRaises(RuntimeError):
                        record(owner=dict(state, selection={}))
                if phase == "reopened":
                    with self.assertRaises(RuntimeError):
                        record(owner=dict(state, can_undo=True))
                record()
                self.assertEqual(proof[phase]["snapshot"], snapshot)

    def test_board_uses_canonical_issue_and_prohibits_reader_writes(self):
        for wrong, controls in ((True, 1), (False, 2), (False, 1)):
            viewer = Mock()
            viewer.command.side_effect = [dict(count=controls), dict(count=0)]
            card = dict(kind=dict(issue_id=OTHER if wrong else TASK))
            api = Mock(side_effect=[card, [card]])
            with self.subTest(wrong=wrong, controls=controls), patch.object(scenario.links, "click_card") as click:
                if wrong or controls > 1:
                    with self.assertRaises(RuntimeError):
                        scenario.board_card(viewer, api, "spaces/space", ISSUE)
                else:
                    self.assertEqual(scenario.board_card(viewer, api, "spaces/space", ISSUE), card)
                    click.assert_called_once_with(viewer)
                    self.assertEqual(api.call_args_list[0].kwargs["kind"]["issue_id"], TASK)
                    viewer.ready.assert_any_call(f'id:task-view-title label:"{ISSUE["title"]}" within=task-editor')


if __name__ == "__main__":
    unittest.main()
