"""NervBot protocol on in-memory requests, synthetic files and fake Kit only."""
import hashlib
import io
import json
import os
import sys
import unittest
import uuid
from contextlib import contextmanager, redirect_stderr, redirect_stdout
from functools import partial
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation

bot = import_module("native-nervbot")
duo, smoke, identity = bot.duo, bot.smoke, bot.identity
ADDRESS = "127.0.0.1:49152"
SERVER = "http://" + ADDRESS
USER = "019b2be7-1234-7000-8000-0123456789ab"
KEY_ID = "019b2be7-1234-7000-8000-0123456789ac"
ISSUE = dict(key="ЗАП-1", title="Согласовать макет", status="in_progress", start_date=None, due_date=None)
CHAT = "/v1/chat/completions"


def chat(text, **fields):
    return json.dumps(dict(model=bot.MODEL, messages=[dict(role="user", content=text)], **fields)).encode()


class RuntimeGuards(unittest.TestCase):
    def test_preflight_forbids_implicit_database_or_optional_modes(self):
        good = "postgres://127.0.0.1:49154/owned_test"
        with patch.object(sys, "argv", ["native-nervbot.py"]), patch.dict(os.environ, clear=True):
            with self.assertRaises(RuntimeError):
                bot.preflight()
            for url in ("", "postgres://localhost:49154/own_test", "postgres://127.0.0.1/own_test",
                        "postgres://example.test:49154/own_test", "postgres://127.0.0.1:49154/product"):
                os.environ["TEST_DATABASE_URL"] = url
                with self.assertRaises(RuntimeError):
                    bot.preflight()
            os.environ["TEST_DATABASE_URL"] = good
            bot.preflight()
            for mode in ("--openrouter", "--bundle", "--server-only"):
                with patch.object(sys, "argv", ["native-nervbot.py", mode]), self.assertRaises(RuntimeError):
                    bot.preflight()

    def test_all_modes_stop_before_resources_even_with_opt_ins(self):
        with patch.dict(os.environ, TEST_DATABASE_URL="postgres://127.0.0.1:49155/own_test",
                        NERVEBOARD_TEST_KEYCHAIN="synthetic-local", NERVEBOARD_TEST_NERVBOT="local-mock"), \
             patch.object(duo, "pinned_client") as pin, patch.object(smoke, "isolated_server") as server, \
             patch.object(bot, "TCPServer") as listener, patch.object(smoke.subprocess, "Popen") as process:
            for args in ([], ["--bundle"], ["--openrouter"], ["--server-only"], ["--mock"]):
                with patch.object(sys, "argv", ["native-nervbot.py", *args]), self.assertRaisesRegex(RuntimeError, "disabled"):
                    bot.main()
            for resource in (pin, server, listener, process):
                resource.assert_not_called()

    def test_no_alternate_launch_or_metadata_reader(self):
        launcher = import_module("native-bundle")
        mock = dict(url="http://127.0.0.1:49153/v1", model=bot.MODEL, key="nervboard-test-fixture")
        with patch.object(identity, "verify_bundle") as bundle, patch.object(identity, "verify_pinned_client") as pin, \
             patch.object(smoke.subprocess, "Popen") as proc:
            for keychain in (True, False):
                with self.assertRaisesRegex(RuntimeError, "Launch Services"):
                    with launcher.desktop(None, None, identity.APP, mock=mock, keychain=keychain):
                        self.fail("bundle launch")
            with self.assertRaisesRegex(RuntimeError, "disabled"):
                with smoke.child(identity.CLIENT, mock=mock, keychain=True):
                    self.fail("direct launch")
            with self.assertRaisesRegex(RuntimeError, "metadata"):
                bot.present(identity.TEST["keychain_service"], "fixture")
            for resource in (bundle, pin, proc):
                resource.assert_not_called()

    def test_timeout_and_driver_error_never_capture_or_echo(self):
        key = bot.MockAPI(49153, ISSUE).key
        replies = [dict(ok=True, windows=[dict(visible=False, denied=False)]), dict(ok=False, error=key),
                   dict(ok=True, elements=[]), dict(ok=True)]
        proc = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO("".join(json.dumps(r) + "\n" for r in replies)))
        ui = smoke.Window(proc, None, "nervbot", "a@example.test", "synthetic")
        with self.assertRaises(RuntimeError) as error:
            ui.command("type " + key)
        self.assertFalse(key in str(error.exception))
        with patch.object(smoke.time, "monotonic", side_effect=[0, 1, 10]), self.assertRaisesRegex(RuntimeError, "timed out"):
            ui.ready("id:bot-save")
        self.assertNotIn("screenshot", proc.stdin.getvalue())


class MockProtocol(unittest.TestCase):
    def setUp(self):
        self.api = bot.MockAPI(49153, ISSUE)
        self.auth = "Bearer " + self.api.key

    def test_loopback_and_per_run_credentials_only(self):
        self.assertEqual(self.api.url, "http://127.0.0.1:49153/v1")
        self.assertTrue(self.api.key.startswith("nervboard-test-"))
        self.assertTrue(self.api.key != bot.MockAPI(49153, ISSUE).key)
        for port in (0, 80, 8787, 8788, 65536, "49153/other"):
            with self.assertRaises(RuntimeError):
                bot.MockAPI(port, ISSUE)
        for url in ("https://example.test", "http://localhost:49152", "http://127.0.0.1:49153"):
            window = Mock()
            with self.assertRaises(RuntimeError):
                bot.exercise(window, self.api, url, USER, Mock())
            window.assert_not_called()

    def test_http_handler_never_logs_or_reflects_credentials(self):
        log = io.StringIO()
        for length, status in (("0", 200), (self.api.key, 400), ("-1", 400)):
            data = (f"GET /v1/models HTTP/1.1\r\nAuthorization: {self.auth}\r\nContent-Length: {length}\r\n\r\n")
            stream = Mock()
            stream.makefile.return_value = io.BytesIO(data.encode())
            reply = io.BytesIO()
            stream.sendall.side_effect = reply.write
            with redirect_stdout(log), redirect_stderr(log):
                bot.Provider(stream, ("127.0.0.1", 49154), SimpleNamespace(api=self.api))
            self.assertTrue(reply.getvalue().startswith(f"HTTP/1.0 {status} ".encode()))
            self.assertFalse(self.api.key.encode() in reply.getvalue())
        self.assertFalse(log.getvalue())
        self.assertEqual(self.api.events, ["models", "rejected", "rejected"])

    def test_rejected_requests_cannot_disappear_from_evidence(self):
        wrong = "Bearer " + bot.MockAPI(49153, ISSUE).key
        for method, path, auth, raw in [
                ("GET", "/v1/models", wrong, b""), ("GET", "/v1/other/models", self.auth, b""),
                ("POST", CHAT, wrong, chat("Reply OK")), ("POST", CHAT, self.auth, b"{"),
                ("POST", CHAT, self.auth, chat("Call ping", tools=[])),
                ("POST", CHAT, self.auth, chat("Reply OK", tools=[{}])),
                ("POST", CHAT, self.auth, chat("Reply OK", issues=[ISSUE])),
                ("POST", CHAT, self.auth, chat("Reply OK").replace(bot.MODEL.encode(), b"different"))]:
            status, body = self.api.request(method, path, auth, raw)
            self.assertGreaterEqual(status, 400)
            self.assertEqual(body, {})
            with self.assertRaises(RuntimeError):
                self.api.expect([])
        self.assertEqual(set(self.api.events), {"rejected"})


class ProfileAndRestart(unittest.TestCase):
    def setUp(self):
        self.run_path = identity.create_run()
        self.profile = self.run_path / "client-nervbot"
        self.api = bot.MockAPI(49153, ISSUE)
        self.scope = hashlib.sha256(f"{SERVER}\n{USER}".encode()).hexdigest()
        self.path = self.profile / "nervbot-v1" / (self.scope + ".json")
        self.config = dict(url=self.api.url, model=bot.MODEL, key_id=KEY_ID, enabled=True)
        self.account = partial(bot.saved_account, self.profile, SERVER, USER, self.api.url)

    def test_exact_scope_and_account_only(self):
        self.path.parent.mkdir(parents=True)
        self.path.write_text(json.dumps(self.config))
        expected = hashlib.sha256(f"{self.scope}\n{self.api.url}\n{KEY_ID}".encode()).hexdigest()
        self.assertEqual(self.account(), expected)
        for server, user in ((SERVER, str(uuid.uuid4())), ("http://127.0.0.1:49157", USER)):
            with patch.object(Path, "read_bytes") as read, self.assertRaises(RuntimeError):
                bot.saved_account(self.profile, server, user, self.api.url)
            read.assert_not_called()
        with self.assertRaises(RuntimeError):
            self.account(enabled=False)
        with self.assertRaises(RuntimeError):
            self.account(enabled=None)
        with self.assertRaises(RuntimeError):
            bot.saved_account(self.profile, SERVER, USER, self.api.url + "/other")
        (self.path.parent / "unrelated.json").write_text("{}")
        with patch.object(Path, "read_bytes") as read, self.assertRaises(RuntimeError):
            self.account()
        read.assert_not_called()

    def check_link_refused(self, link):
        self.path.parent.mkdir(parents=True)
        other = self.run_path / "decoy"
        other.write_text("{}")
        link(other, self.path)
        with patch.object(Path, "read_bytes") as read:
            with self.assertRaises(RuntimeError):
                self.account()
            with self.assertRaises(RuntimeError):
                bot.check_no_leak(self.profile, self.api.key)
            read.assert_not_called()

    def test_redirected_file_not_read(self):
        self.check_link_refused(os.symlink)

    def test_shared_file_not_read(self):
        self.check_link_refused(os.link)

    def test_no_key_in_diagnostics_on_leak(self):
        self.path.parent.mkdir(parents=True)
        self.account(enabled=None)
        self.path.write_text("{}")
        leaked = json.dumps(dict(self.config, key=self.api.key)).encode()
        for check in (self.account, partial(bot.check_no_leak, self.profile, self.api.key)):
            with patch.object(Path, "read_bytes", return_value=leaked), self.assertRaises(RuntimeError) as error:
                check()
            self.assertFalse(self.api.key in str(error.exception))

    def test_full_mock_restart_rotation_and_metadata_witness(self):
        binary = self.run_path / "artifact" / identity.CLIENT.name
        window = partial(duo.window, binary, ADDRESS, self.run_path / "screens", "nervbot", "a@example.test", "synthetic")
        launches, keys = [], []

        @contextmanager
        def child(pin, *, mock, keychain, **settings):
            self.assertEqual(pin, binary)
            self.assertTrue(keychain)
            self.assertEqual(mock["url"], self.api.url)
            env = identity.launch_environment(settings, {"NERVBOT_API_KEY": "foreign", "HTTP_PROXY": "foreign"},
                                              mock=mock, keychain=keychain)
            self.assertFalse(any(k.startswith("NERVBOT_") or k == "HTTP_PROXY" for k in env))
            self.assertEqual(env["NERVEBOARD_TEST_KEYCHAIN"], "synthetic-local")
            self.assertEqual(env["NERVEBOARD_TEST_NERVBOT"], "local-mock")
            self.assertEqual(env["NERVEBOARD_DATA_DIR"], str(self.profile))
            self.assertEqual(env["NERVEBOARD_SERVER_URL"], SERVER)
            launches.append("start")
            yield SimpleNamespace(wait=lambda timeout: 0)
            launches.append("exit")

        def kit(proc, screens, name, email, password):
            self.assertIsNone(screens)
            ui = Mock()
            ui.element.return_value = {"label": json.dumps(observation())}
            def command(line):
                if line.startswith("type nervboard-test-"):
                    keys.append(line[5:])
                return {"count": 0}
            def click(field):
                self.assertNotIn(field, ("nervbot-copy", "nervbot-apply"))
                if field == "bot-models" and len(launches) == 1:
                    self.api.request("GET", "/v1/models", "Bearer " + keys[-1], b"")
                if field == "bot-check":
                    auth = "Bearer " + keys[-1]
                    self.api.request("POST", CHAT, auth, chat("Reply OK"))
                    tool = dict(type="function", function=dict(name="ping"))
                    _, reply = self.api.request("POST", CHAT, auth, chat("Call ping", tools=[tool]))
                    self.assertEqual(reply["choices"][0]["message"]["tool_calls"][0]["function"]["name"], "ping")
                if field == "nervbot-ask":
                    context = json.dumps(dict(prompt=bot.PROMPT, issues=[ISSUE]))
                    messages = [dict(role="system", content="fixture"), dict(role="user", content=context)]
                    raw = json.dumps(dict(model=bot.MODEL, messages=messages)).encode()
                    self.api.request("POST", CHAT, "Bearer " + keys[-1], raw)
            ui.command.side_effect = command
            ui.click.side_effect = click
            return ui

        witness = Mock(side_effect=[True, False, True, True, False])
        with patch.object(smoke, "child", child), patch.object(duo, "Window", side_effect=kit), \
             patch.object(bot, "saved_account", side_effect=["first", "second", "second", None]) as config:
            bot.exercise(window, self.api, SERVER, USER, witness)
        self.assertEqual(launches, ["start", "exit", "start", "exit"])
        self.assertTrue(len(keys) == 2 and keys[0] != keys[1])
        scope = self.profile, SERVER, USER, self.api.url
        self.assertEqual(config.call_args_list, [call(*scope), call(*scope), call(*scope, enabled=False),
                                                call(*scope, enabled=None)])
        service = identity.TEST["keychain_service"]
        self.assertEqual(witness.call_args_list, [call(service, item) for item in ("first", "first", "second", "second", "second")])
