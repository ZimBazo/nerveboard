"""Settings scenarios with mock Kit/HTTP/processes and synthetic v1 SQLite only."""
import hashlib
import json
import os
import sqlite3
import sys
import unittest
import uuid
from contextlib import ExitStack, closing, nullcontext
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation

roles = import_module("native-settings-roles")
switch = import_module("native-server-switch")
mods = import_module("native-mods")
duo, smoke = switch.duo, switch.smoke
identity = smoke.identity
A, B = "127.0.0.1:49152", "127.0.0.1:49153"
FIRST, SECOND = "http://" + A, "http://" + B
OWNER, PAGE = uuid.UUID(int=101), uuid.UUID(int=102)
SPACE = dict(id="launch", workspace_id="studio")


def empty_outbox(profile):
    scope = hashlib.sha256(f"{FIRST}\n{OWNER}".encode()).hexdigest()
    path = profile / "notes-v1" / scope / "outbox.sqlite3"
    path.parent.mkdir(parents=True)
    with closing(sqlite3.connect(path)) as db:
        db.executescript("""
            CREATE TABLE outbox(seq INTEGER PRIMARY KEY, server TEXT, user_id BLOB, page_id BLOB,
                                change_id BLOB, update_data BLOB);
            CREATE TABLE outbox_recovery(seq INTEGER PRIMARY KEY REFERENCES outbox(seq));
            CREATE TABLE outbox_local(server TEXT, user_id BLOB, page_id BLOB, version BLOB,
                                      snapshot BLOB, draft TEXT, PRIMARY KEY(server,user_id,page_id));
        """)
    return path


class SettingsEntrypoints(unittest.TestCase):
    def simulate(self, module, *, failed_login_saves=False, changed_snapshot=False):
        run = identity.create_run()
        binary = run / "artifact" / identity.CLIENT.name
        windows, launches = [], []
        text = {FIRST: "", SECOND: ""}
        passwords = {FIRST: smoke.PASSWORD}
        events = []

        def seed(address, *, password=smoke.PASSWORD):
            passwords["http://" + address] = password
            def api(path, **fields):
                if path == "me":
                    return {"id": str(OWNER)}
                if path.startswith("pages/"):
                    revision = len(text[FIRST])
                    if changed_snapshot and text[SECOND]:
                        revision += 1
                    return {"page": dict(id=str(PAGE), revision=revision), "update": [1, revision]}
            return api, SPACE, {"id": str(PAGE)}

        def second(address, *, password):
            self.assertEqual(address, B)
            self.assertNotEqual(password, smoke.PASSWORD)
            passwords[SECOND] = password
            return lambda: {"page": dict(id="second", revision=len(text[SECOND])), "update": [2, len(text[SECOND])]}

        def process(args, *, env, **kwargs):
            self.assertEqual(args, [binary])
            self.assertEqual(events, ["exit"] * len(launches))
            launches.append(env)
            proc = Mock(env=env)
            proc.wait.side_effect = lambda timeout: events.append("exit") or 0
            return nullcontext(proc)

        def window(proc, screens, name, email, password):
            self.assertEqual(screens, run / "screens")
            ui = Mock(email=email, password=password, server=proc.env["NERVEBOARD_SERVER_URL"])
            windows.append(ui)
            def command(line):
                if line.startswith("type http"):
                    ui.server = line[5:]
                if line in ("find id:settings-people", "find id:settings-teams"):
                    return {"count": int(ui.email in (smoke.EMAIL, "admin@example.test"))}
                return {"count": 0}
            def login():
                if ui.password == passwords[ui.server] or failed_login_saves:
                    (ui.profile / "server-url").write_text(ui.server)
            def click(field):
                if field == "login-submit":
                    login()
            ui.login.side_effect = login
            ui.click.side_effect = click
            ui.command.side_effect = command
            ui.append.side_effect = lambda value: text.update({ui.server: value})
            ui.element.side_effect = lambda selector: {"label": json.dumps(observation(text[ui.server]))}
            return ui

        with ExitStack() as stack:
            def stub(obj, name, **kwargs):
                return stack.enter_context(patch.object(obj, name, **kwargs))
            stub(identity, "create_run", return_value=run)
            pin = stub(identity, "pin_client", return_value=binary)
            verify = stub(identity, "verify_pinned_client")
            stub(duo.signal, "signal")
            stub(duo.signal, "alarm")
            stub(smoke, "isolated_server", side_effect=[nullcontext(A), nullcontext(B)])
            stub(smoke, "seed_page", side_effect=seed)
            stub(smoke, "seed", side_effect=second)
            stub(smoke.subprocess, "Popen", side_effect=process)
            stub(duo, "Window", side_effect=window)
            stub(module, "print", create=True)
            stack.enter_context(patch.dict(os.environ, NERVEBOARD_MODS_DIR="foreign", GPUI_KIT_DRIVER_FOREGROUND="1",
                                          NERVEBOARD_TEST_KEYCHAIN="synthetic-local", NERVBOT_API_KEY="foreign"))
            if module is roles:
                stub(roles, "exercise")
            if module is mods:
                def drafts(profile, server, owner, active):
                    self.assertEqual(events, ["exit"])
                    self.assertEqual((server, owner, active), (FIRST, OWNER, PAGE))
                    self.assertEqual(profile, run / "client-mods")
                fixture = stub(mods, "seed_drafts", side_effect=drafts)
            module.main()
            if module is mods:
                fixture.assert_called_once()
            pin.assert_called_once_with(run)
            self.assertEqual(verify.call_args_list, [call(binary)] * len(launches))
        self.assertEqual(events, ["exit"] * len(launches))
        self.assertEqual(len({env["NERVEBOARD_DATA_DIR"] for env in launches}), 1)
        for env in launches:
            self.assertEqual(identity.profile_path(env["NERVEBOARD_DATA_DIR"]).parent, run)
            self.assertEqual(env["NERVEBOARD_TEST_SYNTHETIC"], "1")
            self.assertEqual(env["GPUI_KIT_DRIVER"], "stdin")
            for key in ("NERVEBOARD_MODS_DIR", "GPUI_KIT_DRIVER_FOREGROUND", "NERVEBOARD_TEST_KEYCHAIN", "NERVBOT_API_KEY"):
                self.assertNotIn(key, env)
        return windows, [env["NERVEBOARD_SERVER_URL"] for env in launches]

    def test_roles_uses_admin_in_fresh_direct_window(self):
        windows, urls = self.simulate(roles)
        self.assertEqual(urls, [FIRST])
        self.assertEqual(windows[0].email, roles.EMAIL)

    def test_switch_restarts_at_b_returns_to_a_with_owner_settings_and_checks_all_roles(self):
        (start, restart), urls = self.simulate(switch)
        self.assertEqual(urls, [FIRST, SECOND])
        for role in ("Владелец", "Администратор", "Участник", "Читатель"):
            start.ready.assert_any_call(f'id:profile-role label:"{role}"')
        start.ready.assert_any_call('id:login-error label:"Проверьте почту и пароль или войдите заново."')
        restart.ready.assert_any_call("id:login-server", SECOND)
        self.assertEqual((restart.profile / "server-url").read_text(), FIRST)
        for folder in ("mods-a", "mods-b"):
            restart.ready.assert_any_call("id:mods-path", str(restart.profile.parent / folder))

    def test_switch_refuses_saved_address_change_on_bad_password_or_cross_server_write(self):
        for fault in ("failed_login_saves", "changed_snapshot"):
            with self.subTest(fault=fault), self.assertRaises(RuntimeError):
                self.simulate(switch, **{fault: True})

    def test_mods_three_explicit_starts_overview_consent_upgrade_and_missing_catalog(self):
        (start, second, third), urls = self.simulate(mods)
        self.assertEqual(urls, [FIRST] * 3)
        for ui in (start, second, third):
            ui.ready.assert_any_call("id:login-server", FIRST)
        for ui in (start, second):
            ui.ready.assert_any_call("id:mod-copy")
        second.click.assert_any_call("mod-disable-0")
        second.ready.assert_any_call('id:data-pending label:"1"')
        second.ready.assert_any_call('id:data-drafts label:"1"')
        second.ready.assert_any_call('id:draft-reveal-0 label:"Скопировать черновик"')
        third.command.assert_any_call("find id:mod-run-0")
        self.assertEqual(third.click.call_args_list.count(call("mods-refresh")), 3)
        self.assertTrue((third.profile.parent / "sample mods/unscheduled/manifest.toml").is_file())

    def test_missing_pin_stops_before_any_server_or_launch(self):
        for module in (roles, switch, mods):
            with self.subTest(module=module), patch.object(identity, "create_run"), \
                    patch.object(identity, "pin_client", side_effect=RuntimeError("missing pin")), \
                    patch.object(smoke, "isolated_server") as server, patch.object(smoke.subprocess, "Popen") as proc:
                with self.assertRaisesRegex(RuntimeError, "missing pin"):
                    module.main()
                server.assert_not_called()
                proc.assert_not_called()


class SettingsContracts(unittest.TestCase):
    def test_connection_navigation_waits_for_catalog_even_when_path_already_matches(self):
        for folder in (None, identity.create_run() / "mods-a"):
            with self.subTest(folder=folder):
                ui = Mock(email=smoke.EMAIL)
                ui.command.side_effect = lambda line: {"count": int(line in ("find id:settings-people", "find id:settings-teams"))}
                busy = False

                def click(field):
                    nonlocal busy
                    if field in ("settings-mods", "mods-apply"):
                        busy = True
                    elif field == "settings-connection":
                        self.assertFalse(busy, "Settings ignores navigation during a catalog request")

                def ready(selector, *values):
                    nonlocal busy
                    # The input can already show the typed path before the scan finishes.
                    if selector == "id:mods-refresh":
                        busy = False

                ui.click.side_effect = click
                ui.ready.side_effect = ready
                switch.settings_logout(ui, FIRST, "Владелец", folder=folder)
                ui.click.assert_any_call("settings-connection")
                ui.ready.assert_any_call(f'id:settings-server label:"{FIRST}"')

    def test_seed_uses_distinct_owner_password_without_mutating_other_scenarios(self):
        default = smoke.PASSWORD
        with patch.object(smoke.http.client, "HTTPConnection") as http:
            response = http.return_value.getresponse.return_value
            response.status = 201
            response.read.side_effect = [b'{"token":"synthetic"}', b'{"id":"w"}', b'{"id":"s"}', b'{}'] * 2
            smoke.seed_page(B, password="synthetic-b")
            smoke.seed_page(A)
            calls = http.return_value.request.call_args_list
            owners = [json.loads(c.args[2]) for c in calls if c.args[1] == "/api/v1/auth/register"]
            self.assertEqual([(u["email"], u["password"]) for u in owners],
                             [(smoke.EMAIL, "synthetic-b"), (smoke.EMAIL, default)])
        self.assertEqual(smoke.PASSWORD, default)

    def test_no_default_or_redirected_saved_address_and_no_external_ui_target(self):
        profile = identity.create_run() / "client-pilot"
        profile.mkdir()
        with self.assertRaises(RuntimeError):
            switch.check_saved(profile, FIRST)
        other = profile.parent / "foreign"
        other.write_text(FIRST)
        (profile / "server-url").symlink_to(other)
        with self.assertRaises(RuntimeError):
            switch.check_saved(profile, FIRST)
        ui = Mock()
        for url in ("", "http://127.0.0.1:8787", "https://external.test"):
            with self.assertRaises(RuntimeError):
                switch.select(ui, url)
        self.assertEqual(ui.mock_calls, [])

    def test_initial_v1_snapshot_is_not_evidence_of_new_input(self):
        ui = Mock()
        states = [observation(), observation("Только А")]
        ui.element.side_effect = lambda selector: {"label": json.dumps(states.pop(0))} if selector == smoke.NOTE_STATE else {}
        snapshot = Mock(return_value={"page": dict(id="page", revision=0), "update": [1]})
        with self.assertRaises(RuntimeError):
            switch.write_note(ui, "Только А", snapshot)
        ui.append.assert_called_once_with("Только А")

    def test_no_write_with_wrong_block_id_held_or_history_on_open(self):
        for state in (dict(blocks=[dict(smoke.paragraph(""), id="unexpected")]), dict(held=1), dict(can_redo=True)):
            ui = Mock()
            ui.element.return_value = {"label": json.dumps(observation() | state)}
            with patch("native_task_observation.time.monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
                switch.write_note(ui, "A", Mock())
            ui.append.assert_not_called()

    def test_previous_editor_or_detached_surface_cannot_leak_to_another_account(self):
        for control in ("editor", "block-note-surface"):
            ui = Mock()
            ui.command.side_effect = lambda line: {"count": int(line == "find id:" + control)}
            with self.assertRaisesRegex(RuntimeError, "private note"):
                switch.check_no_editor(ui)

    def test_non_manager_menu_leaks_and_incorrect_denials_fail(self):
        for action in ("settings-people", "settings-teams", "workspace-team"):
            ui = Mock()
            ui.command.side_effect = lambda line: {"count": int(line == "find id:" + action)}
            with self.assertRaises(RuntimeError):
                roles.profile(ui, "Студия", "Участник", "Запуск · Администратор")
        with patch.object(roles.http.client, "HTTPConnection") as http:
            http.return_value.getresponse.return_value.status = 403
            with self.assertRaises(RuntimeError):
                roles.expect_denied(A, "synthetic", "spaces/launch/members", status=404)
            http.return_value.close.assert_called_once()

    def roles_scenario(self, leaked=None):
        ui = Mock()
        ui.element.return_value = {"label": json.dumps(observation())}
        ui.command.return_value = {"count": 0}
        changes = []
        def api(path, **fields):
            if path == "auth/register":
                return dict(user=dict(id="admin"), token="synthetic")
            if fields.get("method") == "PATCH":
                changes.append((path, fields["role"]))
            if path == "workspaces":
                return dict(id="second")
            if path.endswith("/spaces"):
                if fields:
                    return dict(id=fields["name"])
                return [dict(id="Дизайн")] + ([dict(id="extra")] if leaked == "team" else [])
            if path == "workspaces/second/members":
                target = dict(user=dict(id="guest"), role="viewer" if leaked == "role" else "member")
                return target if fields else [target]
            if path == "spaces/launch/members" and not fields:
                members = [dict(user=dict(email="guest@example.test"))]
                if leaked == "invite":
                    members.append(dict(user=dict(email="other@example.test")))
                return members

        with patch.object(roles, "expect_denied") as denied, patch.object(switch, "check_saved"):
            roles.exercise(ui, A, api, SPACE)
        self.assertEqual(denied.call_count, 7)
        denied.assert_any_call(A, "synthetic", "spaces/launch/members", email="outsider@example.test",
                               role="member", status=404)
        self.assertEqual(ui.ready.call_args_list.count(call(roles.DENIED)), 3)
        self.assertEqual([c.args[0] for c in ui.click.call_args_list if c.args[0].startswith("workspace-")],
                         ["workspace-1", "workspace-0", "workspace-1"])
        company = "workspaces/second/members/admin"
        self.assertEqual(changes, [(company, "member"), ("spaces/launch/members/admin", "member"),
                                   (company, "admin"), (company, "member")])

    def test_role_switch_and_three_revocations_require_unchanged_server_results(self):
        self.roles_scenario()
        for leaked in ("team", "invite", "role"):
            with self.subTest(leaked=leaked), self.assertRaisesRegex(RuntimeError, "Revoked"):
                self.roles_scenario(leaked)

    def test_collision_with_active_note_aborts_the_entire_settings_fixture(self):
        profile = identity.create_run() / "client-mods"
        path = empty_outbox(profile)
        ids = [uuid.uuid4() for _ in range(4)] + [PAGE]
        with patch.object(mods.uuid, "uuid4", side_effect=ids), self.assertRaisesRegex(RuntimeError, "active note"):
            mods.seed_drafts(profile, FIRST, OWNER, PAGE)
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            for table in ("outbox", "outbox_local", "outbox_recovery"):
                self.assertEqual(db.execute(f"SELECT COUNT(*) FROM {table}").fetchone(), (0,))

    def test_overview_fixture_is_held_readable_and_scoped_by_both_axes_off_active_page(self):
        profile = identity.create_run() / "client-mods"
        path = empty_outbox(profile)
        mods.seed_drafts(profile, FIRST, OWNER, PAGE)
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            rows = db.execute("SELECT o.server,o.user_id,o.page_id,o.change_id,l.version,l.draft,r.seq "
                              "FROM outbox o JOIN outbox_local l USING(server,user_id,page_id) "
                              "LEFT JOIN outbox_recovery r USING(seq)").fetchall()
        self.assertEqual(len(rows), 3)
        self.assertEqual(sum(row[:2] == (FIRST, OWNER.bytes) for row in rows), 1)
        self.assertEqual(sum(row[0] == FIRST for row in rows), 2)
        self.assertEqual(sum(row[1] == OWNER.bytes for row in rows), 2)
        for _, user, page, change, version, draft, rejection in rows:
            self.assertNotEqual(page, PAGE.bytes)
            for blob in (user, page, change, version):
                self.assertIsInstance(uuid.UUID(bytes=blob), uuid.UUID)
            self.assertTrue(draft.strip())
            self.assertIsNotNone(rejection)
        self.assertEqual(len({row[5] for row in rows}), 3)
        with self.assertRaises(RuntimeError):
            mods.seed_drafts(profile, FIRST, OWNER, PAGE)

    def test_draft_fixture_refuses_missing_wrong_or_redirected_db_before_open(self):
        profile = identity.create_run() / "client-mods"
        path = empty_outbox(profile)
        with patch.object(sqlite3, "connect") as connect:
            for server, owner in ((SECOND, OWNER), (FIRST, uuid.uuid4()), ("", OWNER)):
                with self.assertRaises(RuntimeError):
                    mods.seed_drafts(profile, server, owner, PAGE)
            other = path.rename(profile.parent / "other.sqlite3")
            path.symlink_to(other)
            with self.assertRaises(RuntimeError):
                mods.seed_drafts(profile, FIRST, OWNER, PAGE)
            connect.assert_not_called()
