"""B8.2: real local SQLite fixtures, mocked Kit, HTTP and PostgreSQL."""
import hashlib
import io
import json
import os
import sqlite3
import sys
import tempfile
import unittest
import uuid
from contextlib import closing, contextmanager, nullcontext
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_issue_concurrent import BODY, ISSUE, PATH, REQUEST, SPACE, TASK, UPSTREAM
from test_native_task_scripts import OTHER

scenario = import_module("native-issue-restart")
create = scenario.create
PAGE = dict(id="019b2be7-1234-7000-8000-0123456789af", space_id=SPACE, revision=0)
ACTIVE = dict(ISSUE, version=1, start_date=None, due_date=None)  # Core omits archived=false.
ARCHIVED = dict(ACTIVE, version=2, archived=True)
FIRST = (PATH, 201, TASK, BODY)
RETRY = (PATH, 200, TASK, BODY)
SERVER = "http://" + UPSTREAM
PAYLOAD = dict(input=json.loads(BODY), block_id="second", offset=4, revision=33)


class ReplyTests(unittest.TestCase):
    def test_require_synthetic_database_before_pin_or_launch(self):
        for config in ({}, {"TEST_DATABASE_URL": ""}, {"TEST_DATABASE_URL": "postgres://host/prod"}):
            with self.subTest(config=config), patch.dict(os.environ, config, clear=True), \
                    patch.object(scenario.duo, "pinned_client") as pin, \
                    patch.object(scenario.smoke, "isolated_server") as server:
                with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL"):
                    scenario.main()
                pin.assert_not_called()
                server.assert_not_called()

    def test_no_headers_before_exit_and_complete_reply_on_retry(self):
        server = Mock(server_port=49153)
        reply = scenario.WithheldReply()
        data = json.dumps(ACTIVE).encode()

        def send(status):
            conn.return_value.getresponse.return_value = Mock(status=status, read=Mock(return_value=data))
            req = SimpleNamespace(headers={"Content-Length": str(len(BODY))}, command="PUT", path=PATH,
                                  rfile=io.BytesIO(BODY), wfile=io.BytesIO(), send_response=Mock(),
                                  send_header=Mock(), end_headers=Mock())
            start.call_args.args[1].forward(req)
            return req

        def exit_owner(timeout):
            self.assertGreater(timeout, 0)
            self.assertTrue(reply.committed.is_set())
            self.assertEqual(attempts, [FIRST])
            return True

        with patch.object(create, "ThreadingHTTPServer", return_value=nullcontext(server)) as start, \
                patch.object(create.threading, "Thread") as thread, \
                patch.object(create.http.client, "HTTPConnection") as conn, \
                patch.object(reply.exited, "wait", side_effect=exit_owner) as wait, \
                create.dropping_proxy(UPSTREAM, hold_created=reply) as (_, attempts):
            first = send(201)
            first.send_response.assert_not_called()
            first.end_headers.assert_not_called()
            self.assertEqual(first.wfile.getvalue(), b"")
            retry = send(200)
            retry.send_response.assert_called_once_with(200)
            self.assertEqual(retry.wfile.getvalue(), data)
            wait.assert_called_once()
            create.assert_retry(attempts, SPACE, ACTIVE)
        self.assertFalse(server.daemon_threads)
        thread.return_value.join.assert_called_once_with()

    def test_exit_deadline_is_a_failure(self):
        reply = scenario.WithheldReply()
        with patch.object(reply.exited, "wait", return_value=False), self.assertRaisesRegex(RuntimeError, "exit"):
            reply()

    def test_wrong_task_or_early_replay_is_not_an_explicit_retry(self):
        self.assertEqual(scenario.first_request([FIRST], SPACE, ACTIVE), (REQUEST, BODY))
        for attempts in ([], [FIRST, RETRY], [RETRY], [(PATH + "/tail", 201, TASK, BODY)],
                         [(PATH.replace(SPACE, OTHER), 201, TASK, BODY)], [(PATH, 201, OTHER, BODY)]):
            with self.subTest(attempts=attempts), self.assertRaises(RuntimeError):
                scenario.first_request(attempts, SPACE, ACTIVE)
        for change in (dict(key="ЗАП-2"), dict(version=2), dict(archived=True), dict(title="Другой")):
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                scenario.first_request([FIRST], SPACE, dict(ACTIVE, **change))


class RestartDiskTests(unittest.TestCase):
    def setUp(self):
        root = scenario.smoke.identity.TARGET / "native-runs"
        root.mkdir(parents=True, exist_ok=True)
        tmp = tempfile.TemporaryDirectory(prefix="unit-b82-", dir=root)
        self.addCleanup(tmp.cleanup)
        profile = Path(tmp.name) / "client-owner"
        self.ui = SimpleNamespace(profile=profile, proc=SimpleNamespace(returncode=0))
        scope = hashlib.sha256((SERVER + "\n" + OTHER).encode()).hexdigest()
        self.db = profile / "notes-v1" / scope / "outbox.sqlite3"
        self.db.parent.mkdir(parents=True)
        (profile / "server-url").write_text(SERVER)
        self.scope = (SERVER, *(uuid.UUID(value).bytes for value in (OTHER, PAGE["id"], SPACE, REQUEST)))
        with closing(sqlite3.connect(self.db)) as db:
            db.executescript("""
                CREATE TABLE outbox(seq INTEGER);
                CREATE TABLE outbox_issue_creation(server TEXT,user_id BLOB,page_id BLOB,space_id BLOB,
                                                    request_id BLOB,payload TEXT);
            """)
            db.execute("INSERT INTO outbox_issue_creation VALUES(?,?,?,?,?,?)", (*self.scope, json.dumps(PAYLOAD)))
            db.commit()

    def read(self, complete=False):
        return scenario.disk(self.ui, UPSTREAM, OTHER, PAGE, REQUEST, BODY, "second", complete=complete)

    def test_checked_profile_and_request_then_full_removal_without_reader_writes(self):
        saved = self.db.read_bytes()
        self.assertEqual(self.read(), PAYLOAD)
        with self.assertRaisesRegex(RuntimeError, "unfinished"):
            self.read(complete=True)
        self.assertEqual(self.db.read_bytes(), saved)
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("DELETE FROM outbox_issue_creation")
            db.commit()
        with self.assertRaisesRegex(RuntimeError, "one durable"):
            self.read()
        self.assertIsNone(self.read(complete=True))

    def test_reject_wrong_scope_duplicate_or_stale_location(self):
        row = (*self.scope, json.dumps(PAYLOAD))
        cases = [[row, row]]
        for index in range(len(self.scope)):
            cases.append([(*row[:index], "other" if not index else uuid.uuid4().bytes, *row[index + 1:])])
        for change in (dict(input={}), dict(block_id="p"), dict(offset=0), dict(revision=None)):
            cases.append([(*self.scope, json.dumps(dict(PAYLOAD, **change)))])
        for rows in cases:
            with self.subTest(rows=rows), self.assertRaises(RuntimeError):
                scenario.check_creation(rows, SERVER, OTHER, PAGE, REQUEST, BODY, "second")

    def test_no_read_before_reap_or_from_another_server(self):
        with patch.object(scenario.recovery, "disk_connection") as opened:
            for code in (None, 1, -15):
                self.ui.proc.returncode = code
                with self.assertRaisesRegex(RuntimeError, "reap"):
                    self.read()
            self.ui.proc.returncode = 0
            (self.ui.profile / "server-url").write_text("http://127.0.0.1:49157")
            with self.assertRaisesRegex(RuntimeError, "server"):
                self.read()
            opened.assert_not_called()

    def test_queued_edit_does_not_prove_completion(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.executescript("DELETE FROM outbox_issue_creation; INSERT INTO outbox VALUES(1);")
        with self.assertRaisesRegex(RuntimeError, "queued"):
            self.read(complete=True)


class RestartViewTests(unittest.TestCase):
    def setUp(self):
        self.owner = Mock()
        self.viewer = Mock()
        self.viewer.command.return_value = {"count": 0}

    def check(self, phase, *, extra=False, wrong_revision=False, wrong_selection=False):
        delta = dict(selected=0, held=0, restarted=0, linked=1, undone=2, redone=3, archived=3)[phase]
        saved = dict(page=dict(PAGE, revision=33 + delta + wrong_revision), update=[1])
        issue = None if phase == "selected" else ARCHIVED if phase == "archived" else ACTIVE
        api = Mock(side_effect=[saved, ([issue] if issue else []) + ([ACTIVE] if extra else [])])
        start, end = (17, 21) if phase == "selected" else (0, 0)
        a = dict(can_undo=phase not in ("restarted", "undone"), can_redo=phase == "undone",
                 selection=dict(start=start, end=end + wrong_selection, reversed=False))
        ids = ["p", "second"]
        with patch.object(scenario, "note", side_effect=[a, dict(can_undo=False, can_redo=False)]) as read:
            scenario.observe(self.owner, self.viewer, ids, api, PAGE, phase, issue)
            linked = phase in ("linked", "redone", "archived")
            texts = [create.NOTE, create.LINKED if linked else create.NOTE]
            tasks = [("second", 4, TASK)] if linked else []
            self.assertEqual(read.call_args_list, [
                call(self.owner, texts, ids=ids, tasks=tasks),
                call(self.viewer, texts, ids=ids, tasks=tasks, writable=False)])
            api.assert_called_with(f"spaces/{SPACE}/issues?include_archived=true")

    def test_two_equal_paragraphs_and_exact_second_marker_during_history_and_archive(self):
        for phase in ("selected", "held", "restarted", "linked", "undone", "redone", "archived"):
            with self.subTest(phase=phase):
                self.check(phase)
                for change in (dict(extra=True), dict(wrong_revision=True)):
                    with self.assertRaisesRegex(RuntimeError, "duplicate"):
                        self.check(phase, **change)

    def test_refuse_wrong_selection_or_caret_and_viewer_with_create_control(self):
        for phase in ("selected", "restarted"):
            with self.assertRaises(RuntimeError):
                self.check(phase, wrong_selection=True)
        self.viewer.command.return_value = {"count": 1}
        with self.assertRaisesRegex(RuntimeError, "permissions"):
            self.check("linked")

    def test_archived_label_and_readonly_card_for_both_roles(self):
        api = Mock(side_effect=[[], ARCHIVED])
        for ui in (self.owner, self.viewer):
            ui.command.return_value = {"count": 0}
        with patch.object(scenario.links, "follow_link") as follow:
            self.assertEqual(scenario.archive_task(self.owner, self.viewer, api, "space", ACTIVE), ARCHIVED)
        for ui in (self.owner, self.viewer):
            ui.ready.assert_any_call('role:button id:note-task-0 label:"ЗАП-1  Срок · В архиве"')
            follow.assert_any_call(ui, TASK, "09-archived")
            ui.ready.assert_any_call('id:task-archived label:"В архиве"')
            ui.command.assert_any_call("find id:task-save")
            ui.command.assert_any_call("find id:task-title")
        self.viewer.command.return_value = {"count": 1}
        with patch.object(scenario.links, "follow_link"), self.assertRaisesRegex(RuntimeError, "archived"):
            scenario.archive_task(self.owner, self.viewer, Mock(side_effect=[[], ARCHIVED]), "space", ACTIVE)

    def test_reap_then_read_then_restart_same_profile_before_explicit_retry(self):
        reply = scenario.WithheldReply()
        attempts = []
        queue = []
        profile = Path("client-owner")
        first = Mock(profile=profile)
        first.proc.pid = 1
        first.note_blocks.return_value = {"blocks": [{"id": "p"}, {"id": "second"}]}
        first.command.return_value = {"elements": [{"disabled": True, "visible": True}]}
        second = self.owner
        second.proc.pid = 2

        def click(field):
            self.assertEqual(field, "create-note-issue")
            attempts.append(FIRST)
            reply.committed.set()

        def retry(command):
            self.assertEqual(command, "click id:create-note-issue")
            second.at_start.assert_called_once()
            second.ready.assert_called_with('id:create-note-issue label:"Повторить создание"')
            attempts.append(RETRY)

        first.click.side_effect = click
        second.command.side_effect = retry

        @contextmanager
        def window(binary, address, screens, name, email, password, **kwargs):
            self.assertEqual((address, name), (UPSTREAM, "owner"))
            if not kwargs:
                yield first
                self.assertFalse(reply.exited.is_set())
                queue.append("exit")
                first.proc.returncode = 0
            else:
                self.assertTrue(reply.exited.is_set())
                self.assertEqual(kwargs, dict(profile=profile))
                self.assertEqual(queue, ["exit", "read"])
                yield second
                second.proc.returncode = 0
                queue.append("finished")

        def disk(ui, endpoint, actor, page, request, body, source, *, complete):
            self.assertEqual((request, body, source, ui.proc.returncode), (REQUEST, BODY, "second", 0))
            queue.append("empty" if complete else "read")
            return None if complete else PAYLOAD

        api = Mock(side_effect=[dict(id=OTHER), [ACTIVE], "saved", ["card"], [ARCHIVED]])
        with patch.object(scenario.duo, "window", window), patch.object(scenario.switch, "check_start"), \
                patch.object(scenario, "disk", disk), patch.object(scenario, "note"), \
                patch.object(scenario, "observe", return_value=dict(snapshot="saved")) as observe, \
                patch.object(scenario.concurrent, "board_card", return_value="card"), \
                patch.object(scenario, "archive_task", return_value=ARCHIVED), \
                patch.object(Path, "write_text"):
            proof = scenario.exercise(Path("run/artifact/desktop"), UPSTREAM, self.viewer, api, PAGE, attempts, reply)
        self.assertEqual([c.args[5] for c in observe.call_args_list],
                         ["selected", "held", "restarted", "linked", "undone", "redone", "archived"])
        self.assertEqual(queue, ["exit", "read", "finished", "empty"])
        self.assertEqual((proof["first_pid"], proof["second_pid"]), (1, 2))
        self.assertEqual(attempts, [FIRST, RETRY])
        self.assertEqual(second.click.call_args_list, [call("undo"), call("redo")])


if __name__ == "__main__":
    unittest.main()
