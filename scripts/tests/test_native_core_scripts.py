"""Pure/mocked core script contracts. No application, DB, network, OS dialogs or Keychain."""
import copy
import hashlib
import io
import json
import os
import sqlite3
import struct
import subprocess
import sys
import tempfile
import unittest
import uuid
from contextlib import closing, contextmanager
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import native_identity as identity

smoke = import_module("native-smoke")
duo = import_module("native-duo")
first = import_module("native-first-run")
typing = import_module("native-typing")


def manifest():
    return dict(identity.TEST, protocol=identity.PROTOCOL, isolated=True, driver=True)


def observation(text="", *, ready=True):
    return {"protocol": "block-surface-v1", "blocks": [smoke.paragraph(text)], "group": [],
            "selection": {"start": 0, "end": 0, "reversed": False}, "ready": ready, "connected": True,
            "writable": ready, "pending": 0, "held": 0, "unsubmitted": False, "error": None,
            "can_undo": False, "can_redo": False}


class NativeCoreScriptTests(unittest.TestCase):
    def setUp(self):
        root = identity.TARGET / "native-runs"
        root.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="unit-b63b1-", dir=root)
        self.addCleanup(self.tmp.cleanup)
        self.run = Path(self.tmp.name)
        self.binary = self.run / "artifact/nerveboard-desktop"

    def test_client_deadline_is_per_scenario_and_cleared_after_timeout(self):
        for options, seconds in (({}, 90), ({"timeout": 240}, 240)):
            with self.subTest(seconds=seconds), patch.object(identity, "create_run", return_value=self.run), \
                 patch.object(identity, "pin_client", return_value=self.binary), \
                 patch.object(duo.signal, "signal") as handler, patch.object(duo.signal, "alarm") as alarm:
                with self.assertRaisesRegex(RuntimeError, f"^{seconds} second timeout$"):
                    with duo.pinned_client(**options):
                        alarm.assert_called_once_with(seconds)
                        handlers = dict(call.args for call in handler.call_args_list)
                        handlers[duo.signal.SIGALRM](duo.signal.SIGALRM, None)
                self.assertEqual(alarm.call_args.args, (0,))

    def pin(self):
        source = self.run / "fixture-bundle/Contents/MacOS/nerveboard-desktop"
        source.parent.mkdir(parents=True)
        source.write_bytes(identity.PROTOCOL.encode() + b" synthetic driver build")
        with patch.object(identity, "CLIENT", source), patch.object(identity, "verify_bundle") as bundle, \
             patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(manifest()))):
            pinned = identity.pin_client(self.run)
            identity.verify_pinned_client(pinned)
        bundle.assert_called_once_with()
        self.assertEqual(pinned, self.binary)
        return source

    def settings(self, server="http://127.0.0.1:49152"):
        return {"NERVEBOARD_DATA_DIR": str(self.run / "client-a"), "NERVEBOARD_SERVER_URL": server,
                "GPUI_KIT_DRIVER": "stdin", "GPUI_KIT_DRIVER_SIZE": "1280x800"}

    def test_capture_sends_literal_unicode_path_to_kit(self):
        ui = smoke.Window.__new__(smoke.Window)
        ui.name, ui.screens = "pilot", self.run
        ui.window = dict(width=1280, height=800)

        def driver(line):
            if line.startswith("screenshot "):
                # Kit handles quoted arguments but does not decode JSON Unicode escapes.
                self.assertEqual(line, f'screenshot "{self.run}/profile-Участник-pilot.png"')
                (self.run / "profile-Участник-pilot.png").write_bytes(
                    b"\x89PNG\r\n\x1a\n" + bytes(8) + struct.pack(">II", 1280, 800))
                return {"scale": 1}

        ui.command = driver
        ui.capture("profile-Участник")

    def test_pin_keeps_copy_and_readonly_manifest_in_unique_run(self):
        source = self.pin()
        saved = json.loads((self.binary.parent / "build-manifest.json").read_text())
        self.assertEqual(saved, dict(manifest(), sha256=hashlib.sha256(self.binary.read_bytes()).hexdigest()))
        source.write_bytes(b"later cargo build must not change the pin")
        self.assertIn(identity.PROTOCOL.encode(), self.binary.read_bytes())
        self.assertEqual(self.binary.stat().st_mode & 0o222, 0)
        with patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(manifest()))) as call:
            identity.verify_pinned_client(self.binary)
        self.assertEqual(call.call_args.args[0], [str(self.binary), "--print-build-identity"])
        self.assertEqual(call.call_args.kwargs["env"], {"PATH": os.defpath})

    def test_pin_missing_bundle_has_no_original_app_or_loose_binary_fallback(self):
        with patch.object(identity, "verify_bundle", side_effect=RuntimeError("missing test bundle")), \
             patch.object(identity.subprocess, "run") as command, patch.object(identity.shutil, "copy2") as copy_file:
            with self.assertRaises(RuntimeError):
                identity.pin_client(self.run)
        copy_file.assert_not_called()
        command.assert_not_called()
        self.assertFalse(self.binary.parent.exists())

    def test_pin_refuses_reuse_external_run_and_redirects_before_exec(self):
        self.pin()
        for path in (identity.ROOT / "Nervboard.app", Path("/tmp/nerveboard-kit"),
                     identity.TARGET / "debug", self.run / "nested"):
            with self.subTest(path=path), patch.object(identity.subprocess, "run") as call, self.assertRaises(RuntimeError):
                identity.pin_client(path)
            call.assert_not_called()
        with patch.object(identity, "verify_bundle"), self.assertRaises(FileExistsError):
            identity.pin_client(self.run)
        alias = self.run.parent / (self.run.name + "-alias")
        alias.symlink_to(self.run, target_is_directory=True)
        self.addCleanup(alias.unlink)
        with self.assertRaises(RuntimeError):
            identity.profile_path(alias / "client-a")

    def test_tampered_pin_or_manifest_never_executes(self):
        self.pin()
        manifest_path = self.binary.parent / "build-manifest.json"
        original = manifest_path.read_text()
        for field, value in (("driver", False), ("isolated", False), ("keychain_service", "Nervboard.NervBot.v1"),
                             ("protocol", "old"), ("sha256", "wrong")):
            changed = json.loads(original)
            changed[field] = value
            manifest_path.chmod(0o644)
            manifest_path.write_text(json.dumps(changed))
            with self.subTest(field=field), patch.object(identity.subprocess, "run") as command, self.assertRaises(RuntimeError):
                identity.verify_pinned_client(self.binary)
            command.assert_not_called()
        manifest_path.write_text(original)
        self.binary.chmod(0o755)
        self.binary.write_bytes(identity.PROTOCOL.encode() + b" replaced")
        with patch.object(identity.subprocess, "run") as command, self.assertRaises(RuntimeError):
            identity.verify_pinned_client(self.binary)
        command.assert_not_called()

    def test_profiles_keep_run_and_client_components_without_sibling_or_product_fallback(self):
        for client in ("client-a", "client-b"):
            profile = self.run / client
            self.assertEqual(identity.profile_path(profile), profile)
        for path in (self.run, self.run.parent, identity.TARGET / "dev/nerveboard2-client-a", Path("/tmp/client-a")):
            with self.subTest(path=path), self.assertRaises(RuntimeError):
                identity.profile_path(path)
        with patch.object(identity, "new_run_path", return_value=self.run), self.assertRaises(FileExistsError):
            identity.create_run()

    def test_client_environment_is_allowlisted_and_explicit_on_each_restart(self):
        inherited = dict(self.settings(), OPENAI_API_KEY="real", AWS_ACCESS_KEY_ID="real",
                         SOME_UNKNOWN_CREDENTIAL="real", GH_TOKEN="real", HTTPS_PROXY="https://external.test",
                         DYLD_INSERT_LIBRARIES="foreign", DATABASE_URL="real", TEST_DATABASE_URL="real", PGHOST="foreign",
                         GPUI_KIT_DRIVER_FOREGROUND="1", NERVEBOARD_TEST_KEYCHAIN="synthetic-local",
                         PATH=os.defpath, LANG="en_US.UTF-8")
        for url in ("http://127.0.0.1:49152", "http://127.0.0.1:49153"):
            env = identity.launch_environment(self.settings(url), inherited)
            self.assertEqual(env["NERVEBOARD_SERVER_URL"], url)
            self.assertEqual(env["NERVEBOARD_DATA_DIR"], str(self.run / "client-a"))
            self.assertEqual(env["NO_PROXY"], "127.0.0.1,::1")
            self.assertEqual(set(env), {"PATH", "LANG", "NERVEBOARD_TEST_SYNTHETIC", "NO_PROXY", "no_proxy", *self.settings()})
        for missing in ("NERVEBOARD_DATA_DIR", "NERVEBOARD_SERVER_URL"):
            settings = self.settings()
            del settings[missing]
            with self.assertRaises(RuntimeError):
                identity.launch_environment(settings, inherited)

    def test_child_checks_pin_and_profile_before_popen_and_reaps_after_kill(self):
        self.pin()
        proc = Mock()
        proc.poll.return_value = None
        proc.wait.side_effect = [subprocess.TimeoutExpired("synthetic", 2), 0]
        manager = Mock()
        manager.__enter__ = Mock(return_value=proc)
        manager.__exit__ = Mock(return_value=False)
        with patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(manifest()))) as verify, \
             patch.object(smoke.subprocess, "Popen", return_value=manager) as popen:
            with smoke.child(self.binary, **self.settings()) as child:
                self.assertIs(child, proc)
                verify.assert_called_once()
            self.assertEqual(popen.call_args.args[0], [self.binary])
            self.assertTrue(popen.call_args.kwargs["start_new_session"])
        proc.terminate.assert_called_once()
        proc.kill.assert_called_once()
        self.assertEqual(proc.wait.call_count, 2)
        for binary, settings in ((identity.CLIENT, self.settings()),
                                 (self.binary, dict(self.settings(), NERVEBOARD_DATA_DIR=str(self.run.parent / "other/client-a")))):
            with patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(manifest()))), \
                 patch.object(smoke.subprocess, "Popen") as popen, self.assertRaises((RuntimeError, OSError)):
                with smoke.child(binary, **settings):
                    self.fail("Unsafe child launched")
            popen.assert_not_called()

    def test_window_explicit_restart_reuses_only_own_profile_and_resupplies_server(self):
        launches = []
        @contextmanager
        def child(binary, **settings):
            launches.append((binary, settings))
            yield SimpleNamespace(wait=lambda timeout: 0)
        ui = Mock()
        with patch.object(smoke, "child", child), patch.object(duo, "Window", return_value=ui):
            with duo.window(self.binary, "127.0.0.1:49152", self.run / "screens", "a", "a@example.test", "synthetic") as first_ui:
                profile = first_ui.profile
            with self.assertRaises(FileExistsError):
                with duo.window(self.binary, "127.0.0.1:49152", self.run / "screens", "a", "a@example.test", "synthetic"):
                    self.fail("Implicit profile reuse")
            with duo.window(self.binary, "127.0.0.1:49153", self.run / "screens", "a", "a@example.test", "synthetic", profile=profile):
                pass
            with self.assertRaises(RuntimeError):
                with duo.window(self.binary, "127.0.0.1:49153", self.run / "screens", "b", "b@example.test", "synthetic", profile=profile):
                    self.fail("Cross-client reuse")
        self.assertEqual([settings["NERVEBOARD_SERVER_URL"] for _, settings in launches],
                         ["http://127.0.0.1:49152", "http://127.0.0.1:49153"])
        self.assertTrue(all(settings["NERVEBOARD_DATA_DIR"] == str(self.run / "client-a") for _, settings in launches))

    def test_artifact_paths_are_confined_before_driver_commands(self):
        self.assertEqual(identity.output_path(self.run / "screens/one.png"), self.run / "screens/one.png")
        for path in ("/tmp/native.png", identity.ROOT / "native.png", identity.TARGET / "screens"):
            with self.subTest(path=path), self.assertRaises(RuntimeError):
                identity.output_path(path)
        proc = Mock()
        with self.assertRaises(RuntimeError):
            smoke.Window(proc, "/tmp/screens", "a", "a@example.test", "synthetic")
        proc.stdin.write.assert_not_called()

    def test_selector_contract_reads_blocks_tasks_and_selection_not_fake_dom_value(self):
        task = "019b2be7-1234-7000-8000-0123456789ab"
        state = observation("Привет🙂\ufffc")
        state["blocks"][0]["tasks"] = [[8, task]]
        self.assertEqual(smoke.read_note_state({"label": json.dumps(state), "value": "incorrect"}), state)
        for element in ({"value": "legacy full text", "label": "Текст заметки"}, {"value": json.dumps(state)}):
            with self.assertRaises(RuntimeError):
                smoke.read_note_state(element)
        for mutate in (lambda s: s["blocks"].append(dict(s["blocks"][0])),
                       lambda s: s["blocks"][0].update(tasks=[[0, task]]),
                       lambda s: s["blocks"][0].update(tasks=[[8, "[[issue:old]]"]]),
                       lambda s: s.update(unsubmitted=True), lambda s: s.update(held=1),
                       lambda s: s.update(error="synthetic refusal"), lambda s: s["selection"].update(end=100)):
            invalid = copy.deepcopy(state)
            mutate(invalid)
            with self.assertRaises(RuntimeError):
                smoke.read_note_state({"label": json.dumps(invalid)})

    def test_group_is_a_contiguous_ordered_list_independent_of_text_selection(self):
        state = observation("а")
        state["blocks"].extend(dict(smoke.paragraph(""), id=i) for i in ("b", "c"))
        for group in ([], ["b"], ["p", "b"], ["b", "c"]):
            value = dict(state, group=group)
            self.assertEqual(smoke.parse_note_state({"label": json.dumps(value)}), value)
        for group in (None, "p", ["missing"], ["b", "b"], ["b", "p"], ["p", "c"], ["b", "c", "p"]):
            with self.subTest(group=group), self.assertRaises(RuntimeError):
                smoke.parse_note_state({"label": json.dumps(dict(state, group=group))})
        del state["group"]
        with self.assertRaises(RuntimeError):
            smoke.parse_note_state({"label": json.dumps(state)})
        for changes in (dict(ready=False), dict(unsubmitted=True), dict(selection=dict(start=0, end=1, reversed=False)),
                        dict(selection=dict(start=0, end=0, reversed=True))):
            with self.subTest(changes=changes), self.assertRaises(RuntimeError):
                smoke.parse_note_state({"label": json.dumps(dict(state, group=["p"], **changes))})

    def test_ready_state_does_not_wait_for_enabled_undo_or_use_value_selector(self):
        ui = smoke.Window.__new__(smoke.Window)
        ui.name = "pure"
        values = iter([observation(ready=False), observation()])
        ui.element = Mock(side_effect=lambda selector: {"label": json.dumps(next(values))} if selector == smoke.NOTE_STATE else {})
        ui.command = Mock()
        state = ui.note_blocks([""], ids=["p"])
        self.assertFalse(state["can_undo"])
        self.assertNotIn("id:undo", [call.args[0] for call in ui.element.call_args_list])
        ui.command.assert_called_once_with("wait 100")
        for selector in (smoke.NOTE_INPUT, smoke.NOTE_STATE):
            with self.assertRaises(RuntimeError):
                smoke.Window.element(ui, selector, "old value assertion")

    def test_real_driver_input_encoding_and_anchored_caret_contract(self):
        ui = smoke.Window.__new__(smoke.Window)
        ui.proc = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO('{"ok":true}\n'))
        ui.name = "pure"
        ui.click_selector = Mock()
        ui.at_start()
        ui.insert("Кириллица 🙂\n literal")
        sent = ui.proc.stdin.getvalue().splitlines()
        self.assertEqual(sent[0], "key cmd-a left")
        self.assertEqual(json.loads(sent[1].removeprefix("type ")), "Кириллица 🙂\n literal")
        ui.click_selector.assert_called_once_with(smoke.NOTE_INPUT)
        state = observation("a!bCDx?y")
        state["selection"].update(start=4, end=4)
        duo.assert_caret(state, 4)
        with self.assertRaises(RuntimeError):
            duo.assert_caret(state, 3)  # Obsolete full-text caret-diff expectation must fail.

    def test_note_typing_is_one_unpaced_driver_burst_without_retry_or_assumed_undo_group(self):
        ui = smoke.Window.__new__(smoke.Window)
        seen = []
        def read(expected=None, **_kwargs):
            if expected is not None:
                seen.append(tuple(expected))
            return observation("Старт")
        ui.note_blocks = Mock(side_effect=read)
        ui.at_end, ui.insert, ui.reply = Mock(), Mock(), Mock()
        ui.append("🙂!")
        ui.insert.assert_called_once_with("🙂!")
        self.assertEqual(seen, [("Старт🙂!",)])
        self.assertEqual(ui.note_blocks.call_count, 2)
        self.assertEqual(ui.reply.call_count, 1)
        ui.insert.reset_mock()
        ui.note_blocks.side_effect = [observation("Старт"), RuntimeError("stale refusal")]
        with self.assertRaises(RuntimeError):
            ui.append("xy")
        ui.insert.assert_called_once_with("xy")  # No retry or partial-command pacing.
        with self.assertRaises(RuntimeError):
            ui.append("implicit\nstructure")

    def test_seed_requires_revision_zero_nonempty_snapshot_not_legacy_empty_update(self):
        page = {"id": "synthetic-page", "revision": 0}
        issue, card = {"id": "synthetic-issue"}, {"id": "synthetic-card"}
        # Yjs V1 common initial roots=["p"], replica 0; production decoding is
        # checked by the actual empty-p observation, not reimplemented in Python.
        initial = {"page": page, "update": list(b"\x01\x01\x00\x00\x08\x01\x05roots\x01\x77\x01p\x00")}
        api = Mock(side_effect=[issue, card, [issue], [card], initial])
        with patch.object(smoke, "seed_page", return_value=(api, {"id": "synthetic-space"}, page)):
            snapshot = smoke.seed("127.0.0.1:49152")
        self.assertTrue(callable(snapshot))  # Decoding/content is checked by the native observation.
        for invalid in ([], None, "v1", [True], [-1], [256], [1.0]):
            api = Mock(side_effect=[issue, card, [issue], [card], dict(initial, update=invalid)])
            with self.subTest(update=invalid), patch.object(smoke, "seed_page", return_value=(api, {"id": "synthetic-space"}, page)):
                with self.assertRaises(RuntimeError):
                    smoke.seed("127.0.0.1:49152")
        for invalid_page in (dict(page, revision=1), dict(page, id="other-page")):
            api = Mock(side_effect=[issue, card, [issue], [card], dict(initial, page=invalid_page)])
            with patch.object(smoke, "seed_page", return_value=(api, {"id": "synthetic-space"}, page)), self.assertRaises(RuntimeError):
                smoke.seed("127.0.0.1:49152")

    def test_burst_disk_proof_requires_exact_scoped_acknowledged_snapshot(self):
        profile = self.run / "client-typing-probe"
        user = "019b2be7-1234-7000-8000-0123456789ab"
        scope = hashlib.sha256(("http://127.0.0.1:49152\n" + user).encode()).hexdigest()
        path = profile / f"notes-v1/{scope}/outbox.sqlite3"
        path.parent.mkdir(parents=True)
        page = "019b2be7-1234-7000-8000-0123456789ac"
        saved = {"page": {"id": page}, "update": [1, 2, 3]}
        with closing(sqlite3.connect(path)) as db, db:
            db.execute("CREATE TABLE outbox (id TEXT)")
            db.execute("CREATE TABLE outbox_local (server TEXT,page_id BLOB,snapshot BLOB,draft TEXT,user_id BLOB)")
            db.execute("INSERT INTO outbox_local VALUES (?,?,?,NULL,?)",
                       ("http://127.0.0.1:49152", uuid.UUID(page).bytes, bytes(saved["update"]), uuid.UUID(user).bytes))
        self.assertTrue(typing.disk_proof(profile, "127.0.0.1:49152", saved)["exact_http_bytes"])
        wal = path.with_name(path.name + "-wal")
        wal.write_bytes(b"uncheckpointed")
        with self.assertRaises(RuntimeError):
            typing.disk_proof(profile, "127.0.0.1:49152", saved)
        wal.unlink()
        for statement in ("UPDATE outbox_local SET server='http://127.0.0.1:49153'",
                          "UPDATE outbox_local SET page_id=X'00000000000000000000000000000000'",
                          "UPDATE outbox_local SET user_id=X'00000000000000000000000000000000'",
                          "UPDATE outbox_local SET snapshot=X'01'",
                          "UPDATE outbox_local SET draft='memory is not acknowledged'",
                          "INSERT INTO outbox VALUES ('pending')"):
            with closing(sqlite3.connect(path)) as db, db:
                db.execute(statement)
            with self.subTest(statement=statement), self.assertRaises(RuntimeError):
                typing.disk_proof(profile, "127.0.0.1:49152", saved)
            with closing(sqlite3.connect(path)) as db, db:
                db.execute("DELETE FROM outbox")
                db.execute("UPDATE outbox_local SET server=?,page_id=?,snapshot=?,draft=NULL,user_id=?",
                           ("http://127.0.0.1:49152", uuid.UUID(page).bytes, bytes(saved["update"]), uuid.UUID(user).bytes))

    def test_first_run_and_smoke_entrypoints_pin_before_server_and_pass_explicit_profile(self):
        order = []
        @contextmanager
        def server():
            order.append("server")
            yield "127.0.0.1:49152"
        @contextmanager
        def child(binary, **settings):
            order.append("client")
            self.assertEqual(binary, self.binary)
            self.assertEqual(settings["NERVEBOARD_SERVER_URL"], "http://127.0.0.1:49152")
            self.assertEqual(identity.profile_path(settings["NERVEBOARD_DATA_DIR"]).parent, self.run)
            self.assertNotIn("NO_PROXY", settings)  # Central scrub/loopback configuration owns it.
            yield Mock()
        def pin(run):
            self.assertEqual(run, self.run)
            order.append("pin")
            return self.binary
        for module in (first, smoke):
            order.clear()
            with self.subTest(module=module.__name__), patch.object(identity, "create_run", return_value=self.run), \
                 patch.object(identity, "pin_client", side_effect=pin), patch.object(smoke, "isolated_server", server), \
                 patch.object(smoke, "child", child), patch.object(smoke, "seed"), patch.object(module, "exercise") as exercise, \
                 patch.object(module.signal, "signal"), patch.object(module.signal, "alarm"), \
                 patch.object(sys, "argv", [module.__file__]), patch("sys.stdout", new_callable=io.StringIO):
                module.main()
            self.assertEqual(order, ["pin", "server", "client"])
            exercise.assert_called_once()


if __name__ == "__main__":
    unittest.main()
