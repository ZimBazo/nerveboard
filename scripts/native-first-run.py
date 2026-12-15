#!/usr/bin/env python3
"""Create an account and a note through GPUI, then log back in to verify persistence.

Use the macOS builds and local test database described in native-smoke.py.
Run python3 scripts/native-first-run.py from the repository root.
"""

import json
import mmap
import signal
import sys
import tempfile
import time
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
smoke = import_module("native-smoke")


def exercise(client, screens):
    def command(line):
        print(line, file=client.stdin, flush=True)
        reply = client.stdout.readline()
        if not reply:
            raise RuntimeError("Kit driver closed stdout")
        result = json.loads(reply)
        if not result["ok"]:
            raise RuntimeError(f"Kit {line.split()[0]} failed: {result['error']}")
        return result

    def capture(name):
        command("frame 3")
        path = screens / f"{name}.png"
        command(f"screenshot {path}")
        print(path)

    def ready(selector, value=None):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            found = command(f"find {selector}")["elements"]
            if len(found) == 1 and found[0]["visible"] and not found[0]["disabled"]:
                if value is None or found[0]["value"] == value:
                    return
            command("wait 100")
        capture("failure")
        raise RuntimeError(f"Timed out waiting for {selector}")

    def click(selector, screen=None):
        ready(selector)
        if screen:
            capture(screen)
        command(f"click {selector}")

    def fill(field, text):
        click(f"id:{field}")
        command(f"type {text}")
        if field != "login-password":
            ready(f"id:{field}", text)

    def credentials():
        fill("login-email", smoke.EMAIL)
        fill("login-password", smoke.PASSWORD)

    windows = command("windows")["windows"]
    if len(windows) != 1 or windows[0]["visible"] or windows[0]["denied"]:
        raise RuntimeError(f"Expected one hidden, controllable Kit window, got {windows}")
    click("id:auth-mode label:Зарегистрироваться", "01-login")
    fill("login-name", "Алина Орлова")
    credentials()
    click("id:login-submit label:Зарегистрироваться", "02-registration")
    for i, (item, label, name) in enumerate([
        ("workspace", "Создать рабочую область", "Студия Контур"),
        ("space", "Создать пространство", "Дизайн"),
        ("note", "Создать заметку", "План запуска"),
    ]):
        click(f'id:empty-create label:"{label}"', f"{3 + 2*i:02}-{item}-empty")
        fill("create-name", name)
        click("id:create-submit label:Создать", f"{4 + 2*i:02}-{item}-create")

    ready("id:undo")  # Enabled once the WebSocket snapshot arrives.
    ready(smoke.NOTE_INPUT, "")
    click("id:editor", "09-editor")
    command(f"type {smoke.TEXT}")
    ready(smoke.NOTE_INPUT, smoke.TEXT)
    command("wait 200")  # Allow the sync indicator to repaint for the screenshot.
    click("id:logout", "10-written")  # The editor blocks logout while edits are pending.
    ready("id:login-email", "")
    capture("11-logged-out")
    credentials()
    click("id:login-submit label:Войти")
    for item in ("workspaces", "space-0", "page-0", "undo"):
        ready(f"id:{item}")
    ready(smoke.NOTE_INPUT, smoke.TEXT)
    capture("12-reopened")
    command("quit")
    if client.wait(timeout=4) != 0:
        raise RuntimeError("Desktop exited with an error")


def abort(signum, frame):
    raise RuntimeError("60 second timeout" if signum == signal.SIGALRM else "Terminated")


if __name__ == "__main__":
    with smoke.CLIENT.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as binary:
        if sys.platform != "darwin" or binary.find(b"GPUI_KIT_DRIVER_FOREGROUND") < 0:
            sys.exit("Use a macOS debug build with the native-tests feature")
    signal.signal(signal.SIGALRM, abort)
    signal.signal(signal.SIGTERM, abort)
    signal.alarm(60)
    with smoke.isolated_server() as address, tempfile.TemporaryDirectory() as data:
        with smoke.child(smoke.CLIENT, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=data,
                         GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1440x900",
                         NO_PROXY="127.0.0.1", no_proxy="127.0.0.1") as client:
            exercise(client, Path("target/screens/first-run") / uuid.uuid4().hex[:8])
    print("Native first run passed")
