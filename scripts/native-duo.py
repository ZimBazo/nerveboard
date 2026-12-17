#!/usr/bin/env python3
"""Exercise two independent macOS GPUI clients against one isolated server.

With Compose PostgreSQL running and psql on PATH, run from the repository root
    cargo build --locked -p nerveboard-server -p nerveboard-desktop --features nerveboard-desktop/native-tests
    python3 scripts/native-duo.py

The Kit driver writes both windows to target/screens/duo/<run>/.
"""

import json
import mmap
import shutil
import signal
import sys
import tempfile
import time
import uuid
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
smoke = import_module("native-smoke")


class Window:
    def __init__(self, proc, screens, name, email, password):
        self.proc, self.screens, self.name = proc, screens, name
        self.email, self.password = email, password
        windows = self.command("windows")["windows"]
        if len(windows) != 1 or windows[0]["visible"] or windows[0]["denied"]:
            raise RuntimeError(f"Expected one hidden, controllable Kit window, got {windows}")
        print(f"{name} PID {proc.pid}")

    def send(self, line):
        print(line, file=self.proc.stdin, flush=True)

    def reply(self):
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError(f"{self.name} driver closed stdout")
        result = json.loads(line)
        if not result["ok"]:
            raise RuntimeError(f"{self.name} driver failed: {result['error']}")
        return result

    def command(self, line):
        self.send(line)
        return self.reply()

    def capture(self, phase):
        self.command("frame 3")
        path = self.screens / f"{phase}-{self.name}.png"
        self.command(f"screenshot {path}")
        with (smoke.ROOT / path).open("rb") as image:
            if image.read(8) != b"\x89PNG\r\n\x1a\n":
                raise RuntimeError(f"Invalid screenshot {path}")

    def element(self, selector, *values):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            found = self.command(f"find {selector}")["elements"]
            if len(found) == 1 and found[0]["visible"] and not found[0]["disabled"]:
                if not values or found[0]["value"] in values:
                    return found[0]
            self.command("wait 100")
        self.capture("failure")
        raise RuntimeError(f"{self.name} expected {selector} {values}, got {found}")

    def ready(self, selector, *values):
        return self.element(selector, *values).get("value")

    def click(self, field):
        self.ready(f"id:{field}")
        self.command(f"click id:{field}")

    def fill(self, field, text):
        self.click(field)
        self.command(f"type {text}")
        if field != "login-password":
            self.ready(f"id:{field}", text)

    def login(self, register_as=None):
        self.ready("id:auth-mode")
        if register_as:
            self.click("auth-mode")
            self.fill("login-name", register_as)
        self.fill("login-email", self.email)
        self.fill("login-password", self.password)
        self.click("login-submit")

    def logout(self):
        self.click("logout")
        self.ready("id:login-email", "")

    def at_end(self):
        self.click("editor")
        self.command("key cmd-right")

    def insert(self, text):
        self.send("type " + json.dumps(text, ensure_ascii=False))

    def append(self, text):
        self.at_end()
        self.insert(text)
        self.reply()


@contextmanager
def window(binary, address, screens, name, email, password):
    with tempfile.TemporaryDirectory(prefix=f"duo-{name}-", dir=binary.parent) as data:
        with smoke.child(binary, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=data,
                         GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1280x800",
                         NO_PROXY="127.0.0.1", no_proxy="127.0.0.1") as proc:
            ui = Window(proc, screens, name, email, password)
            yield ui
            ui.command("quit")
            if proc.wait(timeout=4) != 0:
                raise RuntimeError(f"{name} exited with an error")


def exercise(a, b, snapshot):
    b.login(register_as="Борис Соколов")
    b.ready("id:empty-create")
    b.logout()
    a.login()
    b.login()
    a.ready("id:undo")  # Enabled once the editor receives its WebSocket snapshot.
    a.ready(smoke.NOTE_INPUT, "")
    b.ready("id:empty-create")
    b.capture("01-before-invite")
    a.click("team")
    a.ready("id:close-dialog")  # The member list has loaded.
    a.fill("member-email", b.email)
    a.click("member-submit")
    a.ready("id:member-email", "")
    a.capture("02-invited")
    a.click("close-dialog")
    b.click("refresh")
    b.ready("id:undo")
    b.ready(smoke.NOTE_INPUT, "")
    b.capture("03-refreshed")

    revision = 0

    def synced(phase, *expected):
        nonlocal revision
        text = a.ready(smoke.NOTE_INPUT, *expected)
        b.ready(smoke.NOTE_INPUT, text)
        saved = snapshot()
        if not saved["update"] or saved["page"]["revision"] <= revision:
            raise RuntimeError(f"No new server snapshot after {phase}")
        revision = saved["page"]["revision"]
        print(f"{phase} both editors at revision {revision}: {text!r}")
        for ui in (a, b):
            ui.capture(phase)

    a.append("Встреча команды")
    synced("04-first", "Встреча команды")
    a.append(" в пятницу")
    synced("05-owner", "Встреча команды в пятницу")
    b.append(" после обеда.")
    synced("06-both", "Встреча команды в пятницу после обеда.")
    a.command("key cmd-z")
    final = "Встреча команды после обеда."
    synced("07-undo", final)

    # Queue both inserts before reading either reply. Both merge orders are valid.
    left, right = " Будет Алина.", " Будет Борис."
    for ui in (a, b):
        ui.at_end()
    a.insert(left)
    b.insert(right)
    a.reply()
    b.reply()
    synced("08-parallel", final + left + right, final + right + left)
    b.command("key cmd-z")
    synced("09-peer-undo", final + left)
    a.command("key cmd-z")
    synced("10-owner-undo", final)

    # Drop both editors and require a fresh snapshot when signing back in.
    saved = snapshot()
    for ui in (a, b):
        ui.logout()
    for ui in (a, b):
        ui.login()
        ui.ready("id:undo")
        ui.ready(smoke.NOTE_INPUT, final)
        ui.capture("11-reopened")
    if snapshot() != saved:
        raise RuntimeError("Server snapshot changed while reopening the note")

    # A single remote replacement inserts text on both sides of the caret.
    b.click("editor")
    b.command("key cmd-a")
    b.command("type abCDxy")
    a.ready(smoke.NOTE_INPUT, "abCDxy")
    a.at_end()
    a.command("key left left left")
    b.command("key cmd-a")
    b.command("type a!bCDx?y")
    a.ready(smoke.NOTE_INPUT, "a!bCDx?y")
    a.command("type Z")
    synced("12-caret", "a!bCZDx?y")


def abort(signum, frame):
    raise RuntimeError("90 second timeout" if signum == signal.SIGALRM else "Terminated")


@contextmanager
def pinned_client():
    with tempfile.TemporaryDirectory(prefix="nerveboard-kit-") as tmp:
        # Pin the checked binary even if another build replaces target/debug mid-run.
        binary = Path(tmp) / smoke.CLIENT.name
        shutil.copy2(smoke.CLIENT, binary)
        with binary.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as image:
            if sys.platform != "darwin" or image.find(b"GPUI_KIT_DRIVER_FOREGROUND") < 0:
                sys.exit("Use a macOS debug build with the native-tests feature")
        signal.signal(signal.SIGALRM, abort)
        signal.signal(signal.SIGTERM, abort)
        signal.alarm(90)
        try:
            yield binary
        finally:
            signal.alarm(0)


def main():
    run = uuid.uuid4().hex[:8]
    screens = Path("target/screens/duo") / run
    with pinned_client() as binary, smoke.isolated_server() as address:
        print(f"Server {address}, screenshots in {screens}")
        snapshot = smoke.seed(address)
        with window(binary, address, screens, "alina", smoke.EMAIL, smoke.PASSWORD) as owner, \
             window(binary, address, screens, "boris", f"boris-{run}@example.test", uuid.uuid4().hex) as peer:
            exercise(owner, peer, snapshot)
    print(f"Native duo passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
