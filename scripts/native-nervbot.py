"""Blocked direct-pin NervBot scenario. Only the synthetic protocol is testable in B6.7a."""
import hashlib
import json
import os
import sys
import threading
import uuid
from functools import partial
from http.server import BaseHTTPRequestHandler
from importlib import import_module
from socketserver import TCPServer
from urllib.parse import urlsplit

sys.dont_write_bytecode = True
switch = import_module("native-server-switch")
duo, smoke = switch.duo, switch.smoke
identity = smoke.identity
MODEL = "test-model"
PROMPT = "Show my tasks"
PROBE = ["text", "ping"]


class MockAPI:
    """One run, one recipient. Retain event names only, including rejected requests."""
    def __init__(self, port, issue):
        if type(port) is not int:
            raise RuntimeError("Expected the bound loopback mock port")
        self.url = identity.local_url(f"http://127.0.0.1:{port}/v1")
        self.issue = {k: issue[k] for k in ("key", "title", "status", "start_date", "due_date")}
        self.key = "nervboard-test-" + uuid.uuid4().hex
        self.events = []

    def expect(self, events):
        if self.events != events:
            raise RuntimeError("Unexpected local NervBot request sequence")

    def request(self, method, path, authorization, raw):
        self.events.append("rejected")
        if authorization != f"Bearer {self.key}":
            return 401, {}
        if (method, path, raw) == ("GET", "/v1/models", b""):
            self.events[-1] = "models"
            return 200, {"data": [{"id": MODEL}]}
        if (method, path) != ("POST", "/v1/chat/completions"):
            return 404, {}
        message = {"role": "assistant", "content": "OK"}
        try:
            body = json.loads(raw)
            messages = body["messages"]
            if body["model"] != MODEL:
                return 400, {}
            if (messages == [{"role": "user", "content": "Reply OK"}]
                    and set(body) <= {"messages", "model", "max_tokens"}):
                self.events[-1] = "text"
            elif (messages == [{"role": "user", "content": "Call ping"}]
                  and set(body) <= {"messages", "model", "max_tokens", "tools"}
                  and [(t["type"], t["function"]["name"]) for t in body["tools"]] == [("function", "ping")]):
                self.events[-1] = "ping"
                message["tool_calls"] = [{"id": "ping1", "type": "function",
                                          "function": {"name": "ping", "arguments": "{}"}}]
            elif ([m["role"] for m in messages] == ["system", "user"]
                  and json.loads(messages[1]["content"]) == {"prompt": PROMPT, "issues": [self.issue]}):
                self.events[-1] = "ask"
            else:
                return 400, {}
        except (ValueError, KeyError, TypeError, RecursionError):
            return 400, {}
        return 200, {"id": "chatcmpl-test", "object": "chat.completion", "created": 1,
                     "model": MODEL, "choices": [{"index": 0, "message": message, "finish_reason": "stop"}]}


class Provider(BaseHTTPRequestHandler):
    timeout = 3

    def log_message(self, *args):
        pass  # Never log the request line, headers or body, even on error.

    def send_error(self, code, message=None, explain=None):
        self.server.api.events.append("rejected")
        super().send_error(code)  # Avoid echoing input on malformed requests.

    def do_GET(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            size = -1
        if (not 0 <= size <= 128 * 1024 or self.headers.get("Transfer-Encoding")
                or len(self.headers.get_all("Content-Length", [])) > 1
                or len(self.headers.get_all("Authorization", [])) != 1):
            self.send_error(400)
            return
        status, data = self.server.api.request(self.command, self.path, self.headers.get("Authorization"),
                                               self.rfile.read(size))
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    do_POST = do_GET


def owned_profile(profile):
    profile = identity.profile_path(profile)
    identity.run_path(profile.parent)
    if profile.name != "client-nervbot" or not profile.is_dir():
        raise RuntimeError("Expected the owned NervBot profile")
    return profile


def saved_account(profile, server, user, url, *, enabled=True):
    """Match Profile::new and Profile::account. Never discover an account by globbing."""
    identity.local_url(server)
    identity.local_url(url)
    scope = hashlib.sha256(f"{server}\n{uuid.UUID(user)}".encode()).hexdigest()
    path = owned_profile(profile) / "nervbot-v1" / f"{scope}.json"
    if (path.resolve() != path
            or any(p not in (path, path.with_suffix(".lock")) or p.is_symlink() or not p.is_file()
                   or p.stat().st_nlink != 1 for p in path.parent.iterdir())):
        raise RuntimeError("Unexpected or redirected NervBot profile")
    if enabled is None:
        if path.exists():
            raise RuntimeError("NervBot configuration survived deletion")
        return None
    try:
        config = json.loads(path.read_bytes())
        raw_id = config.pop("key_id")
        key_id = uuid.UUID(raw_id)
        if (key_id.version != 7 or str(key_id) != raw_id or config.get("enabled") is not enabled
                or config != dict(url=url, model=MODEL, enabled=enabled)):
            raise ValueError()
    except (ValueError, TypeError, KeyError, AttributeError):
        raise RuntimeError("Invalid synthetic NervBot configuration") from None
    return hashlib.sha256(f"{scope}\n{url}\n{key_id}".encode()).hexdigest()


def check_no_leak(profile, *keys):
    # Only after the child exited. Never follow links into another profile.
    for path in owned_profile(profile).rglob("*"):
        if path.is_symlink() or path.resolve() != path:
            raise RuntimeError("Redirected profile entry")
        if path.is_dir():
            continue
        if not path.is_file() or path.stat().st_nlink != 1:
            raise RuntimeError("Unexpected profile entry")
        data = path.read_bytes()
        if any(key.encode() in data for key in keys):
            raise RuntimeError("Synthetic credential leaked into local profile")


def panel(ui):
    ui.click("settings")
    ui.click("settings-bot")
    ui.ready("id:bot-url")


def check(ui):
    ui.click("bot-check")
    ui.ready('id:bot-result label:"Модель доступна · вызов инструментов подтверждён"')


def exercise(window, api, server, user, present):
    identity.local_url(server)
    identity.local_url(api.url)
    if server + "/v1" == api.url:
        raise RuntimeError("The mock must have its own port")
    service = identity.TEST["keychain_service"]  # Checked by pin + handshake on both launches.
    original = api.key
    mock = dict(url=api.url, model=MODEL, key=original)
    with window(vault_mock=mock) as ui:
        profile = ui.profile
        switch.check_start(ui, server)
        ui.login()
        switch.opened_note(ui)
        panel(ui)
        ui.ready("id:bot-url", "")
        ui.fill("bot-url", api.url)
        ui.click("bot-key")
        ui.command(f"type {original}")
        ui.click("bot-models")
        ui.click("bot-choice-0")
        ui.ready("id:bot-model", MODEL)
        check(ui)
        ui.click("bot-save")
        ui.ready('id:bot-result label:"Настройки сохранены"')
    api.expect(["models"] + PROBE)
    scope = profile, server, user, api.url
    account = saved_account(*scope)
    check_no_leak(profile, original)
    if present(service, account) is not True:
        raise RuntimeError("Missing first synthetic item")

    with window(profile=profile, vault_mock=mock) as ui:
        switch.check_start(ui, server)
        ui.login()
        switch.opened_note(ui)
        panel(ui)
        ui.ready("id:bot-url", api.url)
        ui.ready("id:bot-model", MODEL)
        check(ui)
        ui.click("settings-close")
        ui.click("nav-tools")
        ui.click_selector('label:"Запрос к NervBot"')
        ui.command(f"type {PROMPT}")
        ui.click("nervbot-ask")
        ui.ready("id:nervbot-copy")  # Observe the answer, never click Copy.
        expected = ["models"] + PROBE * 2 + ["ask"]
        api.expect(expected)
        panel(ui)
        ui.click("bot-custom")
        ui.ready("id:bot-url", "")
        ui.fill("bot-url", api.url + "/other")
        ui.click("bot-models")
        ui.ready("id:bot-models")
        api.expect(expected)
        ui.click("settings-close")
        panel(ui)
        ui.ready("id:bot-url", api.url)
        replacement = "nervboard-test-" + uuid.uuid4().hex
        ui.click("bot-key")
        ui.command(f"type {replacement}")
        ui.click("bot-save")
        ui.ready('id:bot-result label:"Настройки сохранены"')
        current = saved_account(*scope)
        if current == account or present(service, account) is not False or present(service, current) is not True:
            raise RuntimeError("Synthetic item was not rotated")
        api.key = replacement
        check(ui)
        ui.click("bot-disable")
        ui.ready('id:bot-result label:"NervBot отключён"')
        if saved_account(*scope, enabled=False) != current or present(service, current) is not True:
            raise RuntimeError("Disable must retain the replacement item")
        ui.click("bot-delete")
        ui.ready('id:bot-result label:"Ключ удалён"')
    saved_account(*scope, enabled=None)
    if present(service, current) is not False:
        raise RuntimeError("Synthetic item survived deletion")
    check_no_leak(profile, original, replacement)
    api.expect(expected + PROBE)


def present(service, account):
    raise RuntimeError("Missing noninteractive, run-owned metadata witness (B6.7b)")


def preflight():
    if len(sys.argv) != 1 or not os.environ.get("TEST_DATABASE_URL"):
        raise RuntimeError("Direct scenario only, with an explicit owned test database")
    db = urlsplit(smoke.test_database_url())
    if db.hostname not in ("127.0.0.1", "::1") or db.port is None:
        raise RuntimeError("Explicit loopback database IP and port required")


def main():
    identity.legacy_keychain_refusal()  # No CLI/env switch, even for a loopback mock.
    preflight()
    with duo.pinned_client() as binary, smoke.isolated_server() as address, \
            TCPServer(("127.0.0.1", 0), Provider) as http:
        server = identity.local_url(f"http://{address}")
        email = f"bot-{uuid.uuid4().hex}@example.test"
        password = uuid.uuid4().hex
        board, space, _ = smoke.seed_page(address, email=email, password=password)
        owner = board("me")
        if owner["email"] != email:
            raise RuntimeError("Expected the newly registered synthetic account")
        issues = f"spaces/{space['id']}/issues"
        issue = board(issues, title="Согласовать макет", status="in_progress")
        http.api = MockAPI(http.server_address[1], issue)

        window = partial(duo.window, binary, address, None, "nervbot", email, password)
        thread = threading.Thread(target=http.serve_forever, daemon=True)
        thread.start()
        try:
            exercise(window, http.api, server, owner["id"], present)
            if board(issues) != [issue]:
                raise RuntimeError("NervBot request changed the synthetic issue")
        finally:
            http.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
