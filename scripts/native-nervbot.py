"""Exercise the macOS Keychain with a disposable key and loopback Chat Completions API."""
import hashlib
import json
import subprocess
from contextlib import nullcontext
import os
import sys
import tempfile
import threading
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
launcher = import_module("native-bundle")
switch = launcher.switch
smoke = switch.smoke
for name in ("NERVBOT_BASE_URL", "NERVBOT_MODEL", "NERVBOT_API_KEY"):
    os.environ.pop(name, None)
KEY = uuid.uuid4().hex
REPLACEMENT = uuid.uuid4().hex
MODEL = "test-model"
calls = []
paths = []


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def authenticated(self):
        paths.append(self.path)
        if self.headers.get("Authorization") == f"Bearer {self.server.expected_key}":
            return True
        self.send_error(401)
        return False

    def do_GET(self):
        if self.authenticated():
            assert self.path == "/v1/models"
            self.reply({"data": [{"id": MODEL}]})

    def do_POST(self):
        if not self.authenticated():
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.path == "/v1/chat/completions" and body["model"] == MODEL
        calls.append(body)
        message = {"role": "assistant", "content": "OK"}
        if body["messages"][-1]["content"] == "Call ping":
            message["tool_calls"] = [{"id": "ping1", "type": "function",
                                      "function": {"name": "ping", "arguments": "{}"}}]
        self.reply({"id": "chatcmpl-test", "object": "chat.completion", "created": 1,
                    "model": MODEL, "choices": [{"index": 0, "message": message,
                                                 "finish_reason": "stop"}]})


def keychain_account(data):
    path, = (Path(data) / "nervbot-v1").glob("*.json")
    cfg = json.loads(path.read_text())
    return hashlib.sha256(f"{path.stem}\n{cfg['url']}\n{cfg['key_id']}".encode()).hexdigest()


def present(account):
    result = subprocess.run(["security", "find-generic-password", "-s", "Nervboard.NervBot.v1",
                             "-a", account], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    assert result.returncode in (0, 44)
    return result.returncode == 0


def panel(ui):
    ui.click("settings")
    ui.click("settings-bot")
    ui.ready("id:bot-url")


def check(ui):
    ui.click("bot-check")
    ui.ready('id:bot-result label:"Модель доступна · вызов инструментов подтверждён"')


def run_openrouter(address, data, screens, app):
    url = "https://openrouter.ai/api/v1"
    smoke.seed(address)
    with launcher.desktop(data, screens, app) as ui:
        switch.select(ui, f"http://{address}")
        ui.login()
        ui.ready("id:editor")
        panel(ui)
        ui.click("bot-openrouter")
        ui.ready("id:bot-url", url)
        ui.click("bot-models")
        choice = ui.element("id:bot-choice-0")["label"]
        assert "/" in choice
        ui.capture("openrouter-models")
        ui.click("bot-choice-0")
        ui.ready("id:bot-model", choice)
        ui.click("bot-key")
        ui.command(f"type {KEY}")
        ui.click("bot-save")
        ui.ready('id:bot-result label:"Настройки сохранены"')
    account = keychain_account(data)
    assert present(account)
    with launcher.desktop(data, screens, app) as ui:
        ui.login()
        ui.ready("id:editor")
        panel(ui)
        ui.ready("id:bot-url", url)
        ui.ready("id:bot-model", choice)
        ui.capture("openrouter-restored")
        ui.click("bot-delete")
        ui.ready('id:bot-result label:"Ключ удалён"')
    assert not present(account)
    print(f"OpenRouter restored {choice}")


def run(address, data, provider, screens, app):
    provider.expected_key = KEY
    url = f"http://127.0.0.1:{provider.server_port}/v1"
    smoke.seed(address)
    with launcher.desktop(data, screens, app) as ui:
        switch.select(ui, f"http://{address}")
        ui.login()
        ui.ready("id:editor")
        panel(ui)
        ui.click("bot-custom")
        ui.ready("id:bot-url", "")
        ui.fill("bot-url", url)
        ui.click("bot-key")
        ui.command(f"type {KEY}")
        ui.click("bot-models")
        ui.click("bot-choice-0")
        ui.ready("id:bot-model", MODEL)
        check(ui)
        assert [c["messages"] for c in calls] == [
            [{"role": "user", "content": text}] for text in ("Reply OK", "Call ping")]
        ui.click("bot-save")
        ui.ready('id:bot-result label:"Настройки сохранены"')
        ui.capture("saved")
        assert len(calls) == 2
    account = keychain_account(data)
    assert present(account)
    for path in Path(data).rglob("*"):
        if path.is_file() and KEY.encode() in path.read_bytes():
            raise RuntimeError("Key leaked into local profile")
    with launcher.desktop(data, screens, app) as ui:
        ui.login()
        ui.ready("id:editor")
        panel(ui)
        ui.ready("id:bot-url", url)
        ui.ready("id:bot-model", MODEL)
        check(ui)
        ui.capture("restored")
        ui.click("settings-close")
        ui.click("nav-tools")
        ui.ready('label:"Запрос к NervBot"')
        ui.command('click label:"Запрос к NervBot"')
        ui.command("type Show my tasks")
        ui.click("nervbot-ask")
        ui.ready("id:nervbot-copy")
        assert len(calls) == 5 and "Согласовать макет" in json.dumps(calls[-1], ensure_ascii=False)
        ui.capture("answer")
        panel(ui)
        ui.click("bot-custom")
        ui.ready("id:bot-url", "")
        ui.fill("bot-url", url + "/other")
        ui.click("bot-models")
        ui.ready("id:bot-models")
        assert len(calls) == 5 and not any("/other" in p for p in paths)
        ui.click("settings-close")
        panel(ui)
        ui.click("bot-key")
        ui.command(f"type {REPLACEMENT}")
        ui.click("bot-save")
        ui.ready('id:bot-result label:"Настройки сохранены"')
        replacement = keychain_account(data)
        assert replacement != account and not present(account) and present(replacement)
        provider.expected_key = REPLACEMENT
        check(ui)
        ui.click("bot-disable")
        ui.ready('id:bot-result label:"NervBot отключён"')
        ui.click("bot-delete")
        ui.ready('id:bot-result label:"Ключ удалён"')
    assert not present(replacement)
    assert not list((Path(data) / "nervbot-v1").glob("*.json"))


if __name__ == "__main__":
    screens = smoke.ROOT / "target/screens/nervbot" / uuid.uuid4().hex[:8]
    print(screens, flush=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        try:
            with smoke.isolated_server() as address, tempfile.TemporaryDirectory() as data:
                with (launcher.bundle() if "--bundle" in sys.argv else nullcontext()) as app:
                    try:
                        if "--openrouter" in sys.argv:
                            run_openrouter(address, data, screens, app)
                        else:
                            run(address, data, provider, screens, app)
                    finally:
                        # Only the generated test profile can have a record in this temporary directory.
                        if list((Path(data) / "nervbot-v1").glob("*.json")):
                            account = keychain_account(data)
                            if present(account):
                                subprocess.run(["security", "delete-generic-password", "-s",
                                                "Nervboard.NervBot.v1", "-a", account],
                                               stdout=subprocess.DEVNULL, check=True)
        finally:
            provider.shutdown()
    print("NervBot Keychain restart passed")
