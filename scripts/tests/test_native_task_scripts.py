"""B6.3b2 pure/mock checks: never start an app, socket, DB or OS service."""
import ast
import copy
import io
import json
import sys
import tempfile
import unittest
from contextlib import ExitStack, contextmanager
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import native_identity as identity
import native_task_observation as observation
from test_native_core_scripts import observation as state_fixture

link = import_module("native-issue-link")
create = import_module("native-issue-create")
assignee = import_module("native-issue-assignee")
duo, smoke = link.duo, link.smoke
TASK = "019b2be7-1234-7000-8000-0123456789ab"
OTHER = "019b2be7-1234-7000-8000-0123456789ac"
REQUEST = "019b2be7-1234-7000-8000-0123456789ad"


def task_state(*, writable=True):
    state = state_fixture("🙂\ufffc")
    state["writable"] = writable
    state["blocks"][0]["tasks"] = [[2, TASK]]
    return state


class NativeTaskObservationTests(unittest.TestCase):
    def ui(self, state):
        ui = Mock()
        ui.element.side_effect = lambda selector: {"label": json.dumps(state)} if selector == smoke.NOTE_STATE else {}
        return ui

    def test_reader_and_writer_wait_for_exact_native_uuid_not_enabled_undo(self):
        for writable in (True, False):
            state = task_state(writable=writable)
            ui = self.ui(state)
            result = observation.note(ui, ["🙂\ufffc"], ids=["p"], tasks=[("p", 2, TASK)], writable=writable)
            self.assertEqual(result, state)
            self.assertFalse(result["can_undo"])
            self.assertEqual([c.args for c in ui.element.call_args_list], [(smoke.NOTE_INPUT,), (smoke.NOTE_STATE,)])
            ui.command.assert_not_called()

    def test_exact_note_refuses_wrong_uuid_offset_order_text_ids_and_access(self):
        cases = [dict(tasks=[("p", 2, OTHER)]), dict(tasks=[("p", 0, TASK)]), dict(ids=["stale-source"]),
                 dict(texts=["[[issue:" + TASK + "]]"]), dict(writable=False), dict(tasks=[])]
        for changes in cases:
            args = dict(texts=["🙂\ufffc"], ids=["p"], tasks=[("p", 2, TASK)], writable=True)
            args.update(changes)
            ui = self.ui(task_state())
            with self.subTest(changes=changes), patch.object(observation.time, "monotonic", side_effect=[0, 0, 9]):
                with self.assertRaises(RuntimeError):
                    observation.note(ui, **args)
            ui.capture.assert_called_once_with("failure-task-observation")

    def test_no_fallback_or_retry_on_invalid_marker_draft_or_refusal(self):
        for mutate in (lambda s: s.update(unsubmitted=True), lambda s: s.update(held=1),
                       lambda s: s.update(error="stale"), lambda s: s["blocks"][0].update(tasks=[[1, TASK]]),
                       lambda s: s["blocks"].append(copy.deepcopy(s["blocks"][0]))):
            state = task_state()
            mutate(state)
            ui = self.ui(state)
            with self.assertRaises(RuntimeError):
                observation.note(ui, ["🙂\ufffc"], ids=["p"], tasks=[("p", 2, TASK)])
            ui.command.assert_not_called()

    def test_uuid_button_index_comes_from_markers_not_text_or_title(self):
        state = task_state(writable=False)
        state["blocks"].insert(0, dict(smoke.paragraph("\ufffc"), id="other-block", tasks=[[0, OTHER]]))
        self.assertEqual(observation.task_selector(state, TASK), "role:button id:note-task-1")
        state["blocks"][1]["tasks"].append([2, TASK])
        with self.assertRaises(RuntimeError):
            observation.task_selector(state, TASK)
        for changed in (dict(pending=1), dict(ready=False), dict(connected=False)):
            state = task_state()
            state.update(changed)
            with self.assertRaises(RuntimeError):
                observation.task_selector(state, TASK)
        with self.assertRaises(RuntimeError):
            observation.task_selector(task_state(), OTHER)

    def test_canonical_uuid_and_task_view_selector_disambiguate_equal_titles(self):
        for invalid in (None, "", TASK.upper(), TASK.replace("-", ""), "[[issue:" + TASK + "]]", "not-a-uuid"):
            with self.subTest(invalid=invalid), self.assertRaises(RuntimeError):
                observation.canonical_uuid(invalid)
        issue = dict(id=TASK, key="DEV-2", title='Макет "новый"')
        selector = observation.issue_selector(issue, "Борис")
        self.assertTrue(selector.startswith(f"role:button id:{TASK} label:"))
        self.assertEqual(json.loads(selector.split(" label:")[1]), 'DEV-2 · Макет "новый" · Ответственный — Борис')
        self.assertNotEqual(selector, observation.issue_selector(dict(issue, id=OTHER), "Борис"))

    def test_follow_link_uses_accessible_button_no_coordinate_click(self):
        ui = self.ui(task_state(writable=False))
        link.follow_link(ui, TASK, "pure-reader")
        ui.click_selector.assert_called_once_with("role:button id:note-task-0")
        ui.command.assert_not_called()
        ui.element.assert_called_once_with(smoke.NOTE_STATE)

    def test_task_button_selector_matches_sibling_not_scroll_descendant(self):
        # Real host layout: editor(surface) and note-task buttons are siblings.
        element = {"role": "button", "path": ["root", "note-body", "note-task-0"]}
        selector = observation.task_selector(task_state(), TASK)
        fields = selector.split()
        self.assertIn("role:" + element["role"], fields)
        self.assertIn("id:" + element["path"][-1], fields)
        self.assertFalse(any(field.startswith("within=") for field in fields))

    def test_proxy_rejects_non_owned_target_shapes_before_socket_or_forward(self):
        for address in ("", "example.org:49152", "127.0.0.1:8787", "127.0.0.1:8788", "localhost:49152",
                        "127.0.0.1:49152?external=1", "user@127.0.0.1:49152", "127.0.0.1:49152/path"):
            with self.subTest(address=address), patch.object(create, "ThreadingHTTPServer") as server, \
                 patch.object(create.http.client, "HTTPConnection") as http:
                with self.assertRaises(RuntimeError):
                    with create.dropping_proxy(address):
                        self.fail("Unsafe proxy target accepted")
                server.assert_not_called()
                http.assert_not_called()

    def test_retry_requires_same_request_body_uuid_and_exact_201_200(self):
        path = f"/api/v1/spaces/synthetic/issue-requests/{REQUEST}"
        body = json.dumps(dict(title="Срок", status="todo", start_date=None, due_date=None)).encode()
        attempts = [(path, 201, TASK, body), (path, 200, TASK, body)]
        issue = dict(id=TASK, title="Срок")
        create.assert_retry(attempts, "synthetic", issue)
        for invalid in (attempts[:1], attempts + attempts[:1],
                        [attempts[0], (path + "-new", 200, TASK, body)],
                        [attempts[0], (path, 201, TASK, body)],
                        [attempts[0], (path, 200, OTHER, body)],
                        [attempts[0], (path, 200, TASK, body + b" ")],
                        [(path, 201, TASK, b'{"title":"wrong","status":"todo"}'),
                         (path, 200, TASK, b'{"title":"wrong","status":"todo"}')]):
            with self.subTest(invalid=invalid), self.assertRaises(RuntimeError):
                create.assert_retry(invalid, "synthetic", issue)
        with self.assertRaises(RuntimeError):
            create.assert_retry(attempts, "different-space", issue)

    def test_three_scripts_have_no_legacy_launch_or_note_value_paths(self):
        for module in (link, create, assignee):
            source = Path(module.__file__).read_text()
            ast.parse(source)
            for obsolete in ("target/screens", "/tmp", "Textarea", "[[issue:", ".app/", "shutil.copy", "keychain=True"):
                self.assertNotIn(obsolete, source)
            for call in (node for node in ast.walk(ast.parse(source)) if isinstance(node, ast.Call)):
                if isinstance(call.func, ast.Attribute) and call.func.attr in ("ready", "element") and len(call.args) > 1:
                    self.assertFalse(isinstance(call.args[0], ast.Attribute) and call.args[0].attr == "NOTE_INPUT")
                if isinstance(call.func, ast.Attribute) and call.func.attr == "window":
                    self.assertEqual(ast.unparse(call.args[0]), "binary")
                    self.assertGreaterEqual(len(call.args), 6)


class NativeTaskScenarioTests(unittest.TestCase):
    def retry(self, issue, request=REQUEST):
        path = f"/api/v1/spaces/space/issue-requests/{request}"
        body = json.dumps(dict(title=issue["title"], status="todo", start_date=None, due_date=None)).encode()
        return [(path, 201, issue["id"], body), (path, 200, issue["id"], body)]

    def test_proxy_drops_first_committed_body_per_request_not_the_retry(self):
        server = Mock()
        server.server_port = 49153
        manager = Mock(__enter__=Mock(return_value=server), __exit__=Mock(return_value=False))
        response = Mock(status=201)
        data = json.dumps({"id": TASK}).encode()
        response.read.return_value = data
        response.getheader.return_value = "application/json"
        conn = Mock()
        conn.getresponse.return_value = response
        with patch.object(create, "ThreadingHTTPServer", return_value=manager) as factory, \
             patch.object(create.threading, "Thread"), patch.object(create.http.client, "HTTPConnection", return_value=conn) as http:
            with create.dropping_proxy("127.0.0.1:49152") as (address, attempts):
                handler = factory.call_args.args[1]
                for request, status, expected in ((REQUEST, 201, data[:1]), (REQUEST, 200, data),
                                                   (OTHER, 201, data[:1])):
                    response.status = status
                    path = f"/api/v1/spaces/space/issue-requests/{request}"
                    body = b'{"title":"synthetic"}'
                    call = SimpleNamespace(headers={"Content-Length": str(len(body))},
                                           command="PUT", path=path, rfile=io.BytesIO(body), wfile=io.BytesIO(),
                                           send_response=Mock(), send_header=Mock(), end_headers=Mock())
                    handler.forward(call)
                    self.assertEqual(call.wfile.getvalue(), expected)
                    self.assertEqual(attempts[-1], (path, status, TASK, body))
                self.assertEqual(address, "127.0.0.1:49153")
                self.assertEqual(len(attempts), 3)
        self.assertTrue(all(call.args == ("127.0.0.1:49152",) for call in http.call_args_list))
        server.shutdown.assert_called_once()

    def test_creation_asserts_one_embed_and_single_embed_undo_not_whole_type_undo(self):
        issue = dict(id=TASK, key="DEV-1", title=create.TITLE, status="todo")
        attempts = self.retry(issue)
        for final_issues in ([issue], []):
            owner, viewer = Mock(), Mock()
            viewer.command.return_value = {"count": 0}
            api = Mock(side_effect=[[issue], [issue], final_issues])
            with patch.object(create, "note") as note, patch.object(link, "follow_link"), patch("sys.stdout", new_callable=io.StringIO):
                if final_issues:
                    self.assertEqual(create.exercise(owner, viewer, api, "space", attempts), issue)
                else:
                    with self.assertRaisesRegex(RuntimeError, "Undoing the embed"):
                        create.exercise(owner, viewer, api, "space", attempts)
            owner.append.assert_called_once_with(create.NOTE)
            owner.at_start.assert_called_once()
            owner.command.assert_called_once_with("key " + " ".join(["shift-right"] * len(create.TITLE)))
            self.assertEqual([call.args[0] for call in owner.click.call_args_list].count("undo"), 1)
            linked = [call for call in note.call_args_list if call.kwargs.get("tasks")]
            self.assertEqual(len(linked), 3)  # Both peers and owner after closing card.
            for call in linked:
                self.assertEqual(call.args[1], [create.TITLE + "\ufffc" + create.NOTE[len(create.TITLE):]])
                self.assertEqual(call.kwargs["tasks"], [("p", len(create.TITLE), TASK)])
            self.assertEqual(note.call_args_list[-1].args[1], [create.NOTE])
            self.assertIs(note.call_args_list[-1].kwargs["writable"], False)

    def test_stale_source_is_not_recreated_and_explicit_insert_undo_leaves_two_issues(self):
        first = dict(id=OTHER, title=create.TITLE)
        issue = dict(id=TASK, title="Удалённый источник")
        issues = [first, issue]
        attempts = self.retry(first, OTHER) + self.retry(issue)
        owner, viewer = Mock(), Mock()
        owner.note_blocks.return_value = {"blocks": [{"id": "p"}, {"id": "source"}]}
        viewer.command.side_effect = lambda cmd: {"count": 1 if "role:button" in cmd else 0}
        api = Mock(side_effect=[issues, issues, issues])
        with patch.object(create, "note") as note, patch.object(link, "follow_link") as follow:
            self.assertEqual(create.stale_source(owner, viewer, api, "space", attempts, first), issue)
        keys = [call.args[0] for call in owner.command.call_args_list]
        self.assertEqual(keys, ["key enter", "key home shift-end", "key cmd-a backspace"])
        owner.click_selector.assert_called_once_with(smoke.NOTE_INPUT)
        calls = note.call_args_list
        self.assertEqual([call.kwargs["ids"] for call in calls[:2]], [["p", "source"]] * 2)
        self.assertTrue(all(call.kwargs["ids"] == ["p"] for call in calls[2:]))
        # Four exact empty/no-marker views bracket retry and explicit re-target.
        for call in calls[2:6]:
            self.assertEqual(call.args[1], [""])
            self.assertNotIn("tasks", call.kwargs)
        self.assertEqual([call.args[0] for call in owner.click.call_args_list],
                         ["create-note-issue"] * 3 + ["undo", "redo"])
        follow.assert_called_once_with(viewer, TASK, "05-reader-created")
        self.assertEqual(api.call_count, 3)

    def test_reader_task_card_rejects_any_write_control(self):
        first = dict(id=OTHER, title=create.TITLE)
        issue = dict(id=TASK, title="Удалённый источник")
        owner, viewer = Mock(), Mock()
        owner.note_blocks.return_value = {"blocks": [{"id": "p"}, {"id": "source"}]}
        viewer.command.return_value = {"count": 2}
        with patch.object(create, "note"), patch.object(link, "follow_link"), self.assertRaisesRegex(RuntimeError, "write controls"):
            create.stale_source(owner, viewer, Mock(return_value=[first, issue]), "space",
                                self.retry(first, OTHER) + self.retry(issue), first)

    def test_assignee_preserves_uuid_status_dates_and_checks_both_view_selectors(self):
        issue = dict(id=TASK, key="DEV-1", title="Макет", status="in_progress", due_date="2026-12-24",
                     start_date="2026-12-23", version=3, assignee={"id": OTHER, "display_name": "Алина"})
        bob = {"id": REQUEST, "display_name": "Борис"}
        expected = dict(issue, version=4, assignee=bob)
        for saved in (expected, dict(expected, due_date=None)):
            owner = Mock()
            with patch("sys.stdout", new_callable=io.StringIO):
                if saved == expected:
                    result = assignee.exercise(owner, Mock(return_value=saved), issue, bob)
                    self.assertEqual(result, expected)
                    self.assertEqual([call.args[0] for call in owner.click_selector.call_args_list],
                                     [observation.issue_selector(issue, "Алина"), observation.issue_selector(expected, "Борис")])
                else:
                    with self.assertRaisesRegex(RuntimeError, "wrong task or other fields"):
                        assignee.exercise(owner, Mock(return_value=saved), issue, bob)

    def test_link_board_and_note_saves_change_only_the_embedded_uuid_and_readers_never_write(self):
        for wrong_board_uuid in (False, True):
            issues = [dict(id=OTHER, key="DEV-1", title="decoy", status="todo", version=1),
                      dict(id=TASK, key="DEV-2", title="target", status="todo", version=1),
                      dict(id=REQUEST, key="DEV-3", title="decoy", status="todo", version=1)]
            snapshot = {"page": {"revision": 1}, "update": [1, 2, 3]}
            board = []
            owner, viewer = Mock(), Mock()
            for ui in (owner, viewer):
                ui.element.return_value = {"bounds": {"x": 100, "y": 100}}
            edits = iter(["Макет согласован", "Готово к выпуску"])
            def click(field):
                if field == "task-save":
                    issues[1] = dict(issues[1], title=next(edits), version=issues[1]["version"] + 1)
            owner.click.side_effect = click
            viewer.command.side_effect = lambda cmd: {"count": 1 if "role:button within=task-editor" in cmd else 0}
            def api(path, method=None, **fields):
                if path == "spaces/space/issues":
                    return copy.deepcopy(issues)
                if path == "pages/page":
                    return copy.deepcopy(snapshot)
                if path == f"issues/{TASK}":
                    self.assertEqual(method, "PATCH")
                    issues[1] = dict(issues[1], title=fields["title"], version=fields["version"] + 1)
                    return copy.deepcopy(issues[1])
                if path == "spaces/space/board":
                    if fields:
                        card = copy.deepcopy(fields)
                        if wrong_board_uuid:
                            card["kind"]["issue_id"] = OTHER
                        board.append(card)
                        return card
                    return board
                if path == "spaces/space/members":
                    return [{"role": "viewer", "user": {"id": OTHER}}]
                if path == "workspaces":
                    return [{"id": "workspace"}]
                return None  # Owned synthetic role changes, not an external API.
            with patch.object(link, "note") as note, patch.object(link, "follow_link") as follow:
                if wrong_board_uuid:
                    with self.assertRaisesRegex(RuntimeError, "same canonical UUID"):
                        link.exercise(owner, viewer, api, "spaces/space/issues", "pages/page")
                    continue
                changed, saved = link.exercise(owner, viewer, api, "spaces/space/issues", "pages/page")
            self.assertEqual(changed["id"], TASK)
            self.assertEqual(changed["title"], "Готово к выпуску")
            self.assertEqual(changed["version"], 4)
            self.assertEqual(saved, snapshot)
            self.assertEqual(board[0]["kind"]["issue_id"], TASK)
            self.assertTrue(all(call.args[1] == TASK for call in follow.call_args_list))
            self.assertTrue(all(call.kwargs.get("tasks") == [("p", 0, TASK)] for call in note.call_args_list[1:]))
            self.assertIn('type "!"', [call.args[0] for call in viewer.command.call_args_list])


class NativeTaskEntrypointTests(unittest.TestCase):
    def setUp(self):
        root = identity.TARGET / "native-runs"
        root.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="unit-b63b2-", dir=root)
        self.addCleanup(self.tmp.cleanup)
        self.run = Path(self.tmp.name)
        self.binary = self.run / "artifact/nerveboard-desktop"
        self.issue = dict(id=TASK, key="DEV-1", title="Срок", version=1,
                          assignee={"id": OTHER, "display_name": "Борис"})
        self.saved = {"page": {"id": "page", "revision": 3}, "update": [1, 2, 3]}

    def run_main(self, module):
        events, launches = [], []
        @contextmanager
        def server():
            events.append("server")
            yield "127.0.0.1:49152"
        @contextmanager
        def child(binary, **settings):
            identity.verify_pinned_client(binary)
            env = identity.launch_environment(settings, inherited={})
            launches.append((binary, env))
            events.append("client")
            yield SimpleNamespace(wait=lambda timeout: 0)
        @contextmanager
        def proxy(address):
            self.assertEqual(address, "127.0.0.1:49152")
            yield "127.0.0.1:49153", [None] * 4
        def pin(run):
            self.assertEqual(run, self.run)
            events.append("pin")
            return self.binary
        def window(proc, screens, *args):
            self.assertEqual(screens, self.run / "screens")
            ui = Mock()
            ui.command.side_effect = lambda cmd: {"count": 1 if "role:button" in cmd else 0}
            return ui
        def api(path, **kwargs):
            if path == "auth/register":
                return {"user": self.issue["assignee"]}
            if path.startswith("pages/"):
                return self.saved
            if path.endswith("/issues"):
                return self.issue if kwargs else [self.issue]
            return self.issue
        with ExitStack() as stack:
            def stub(obj, name, **kwargs):
                return stack.enter_context(patch.object(obj, name, **kwargs))
            stub(identity, "create_run", return_value=self.run)
            stub(identity, "pin_client", side_effect=pin)
            verify = stub(identity, "verify_pinned_client", return_value=self.binary)
            stub(smoke, "isolated_server", new=server)
            stub(smoke, "child", new=child)
            stub(duo, "Window", side_effect=window)
            stub(duo.signal, "signal")
            stub(duo.signal, "alarm")
            if module is not assignee:
                stub(module, "note", return_value=task_state())
            stack.enter_context(patch("sys.stdout", new_callable=io.StringIO))
            if module is link:
                stub(link, "seed", return_value=(api, "spaces/space/issues", "pages/page"))
                stub(link, "exercise", return_value=(self.issue, self.saved))
                stub(link, "follow_link")
            elif module is create:
                stub(smoke, "seed_page", return_value=(api, {"id": "space", "workspace_id": "workspace"}, {"id": "page"}))
                stub(create, "dropping_proxy", new=proxy)
                stub(create, "exercise", return_value=self.issue)
                stub(create, "stale_source", return_value=self.issue)
                stub(link, "follow_link")
            else:
                stub(smoke, "seed_page", return_value=(api, {"id": "space", "workspace_id": "workspace"}, {}))
                stub(assignee, "exercise", return_value=self.issue)
            module.main()
            self.assertEqual(verify.call_count, len(launches))
        self.assertEqual(events[:2], ["pin", "server"])
        self.assertTrue(all(binary == self.binary for binary, _ in launches))
        for _, env in launches:
            self.assertEqual(identity.profile_path(env["NERVEBOARD_DATA_DIR"]).parent, self.run)
            self.assertEqual(env["NERVEBOARD_TEST_SYNTHETIC"], "1")
            self.assertNotIn("NERVEBOARD_TEST_KEYCHAIN", env)
        return launches

    def test_link_launch_and_restart_use_same_explicit_pin_profile_server(self):
        launches = self.run_main(link)
        self.assertEqual(len(launches), 3)
        self.assertEqual(launches[0], launches[2])
        self.assertNotEqual(launches[0][1]["NERVEBOARD_DATA_DIR"], launches[1][1]["NERVEBOARD_DATA_DIR"])
        self.assertTrue(all(env["NERVEBOARD_SERVER_URL"] == "http://127.0.0.1:49152" for _, env in launches))

    def test_create_restarts_keep_owner_proxy_reader_server_and_separate_profiles(self):
        launches = self.run_main(create)
        self.assertEqual(len(launches), 4)
        self.assertEqual(launches[:2], launches[2:])
        self.assertEqual([env["NERVEBOARD_SERVER_URL"] for _, env in launches],
                         ["http://127.0.0.1:49153", "http://127.0.0.1:49152"] * 2)
        self.assertNotEqual(launches[0][1]["NERVEBOARD_DATA_DIR"], launches[1][1]["NERVEBOARD_DATA_DIR"])

    def test_assignee_launch_and_restart_keep_explicit_identity(self):
        launches = self.run_main(assignee)
        self.assertEqual(len(launches), 2)
        self.assertEqual(launches[0], launches[1])
        self.assertEqual(launches[0][1]["NERVEBOARD_SERVER_URL"], "http://127.0.0.1:49152")

    def test_missing_test_bundle_fails_before_server_for_all_three_entrypoints(self):
        for module in (link, create, assignee):
            with self.subTest(module=module.__name__), patch.object(identity, "create_run", return_value=self.run), \
                 patch.object(identity, "pin_client", side_effect=RuntimeError("missing isolated bundle")), \
                 patch.object(smoke, "isolated_server") as server:
                with self.assertRaises(RuntimeError):
                    module.main()
                server.assert_not_called()


if __name__ == "__main__":
    unittest.main()
