#!/usr/bin/env python3
"""Exercise a background macOS GPUI window with the Kit stdin driver.

With Compose PostgreSQL running and psql on PATH, run from the repository root
    cargo build --locked -p nerveboard-server -p nerveboard-desktop --features nerveboard-desktop/native-tests
    python3 scripts/native-smoke.py

PNG files go to target/screens/native-<run>/. The whole run has a 60 second limit.
"""

import argparse
import http.client
import json
import mmap
import os
import re
import signal
import struct
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import contextmanager
from pathlib import Path
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "debug"
CLIENT = BIN / "nerveboard-desktop"
SERVER = BIN / "nerveboard-server"
EMAIL = "alina@example.test"
PASSWORD = uuid.uuid4().hex[:16]
TEXT = "Встреча команды в пятницу"
NOTE_INPUT = 'label:"Текст заметки" within=editor'


@contextmanager
def child(binary, **settings):
    env = dict(os.environ, **settings)
    env.pop("GPUI_KIT_DRIVER_FOREGROUND", None)
    with subprocess.Popen([binary], cwd=ROOT, env=env, start_new_session=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    proc.kill()


@contextmanager
def isolated_server():
    config = (ROOT / ".env.example").read_text()
    url = next((s.partition("=")[2] for s in config.splitlines() if s.startswith("TEST_DATABASE_URL=")), "")
    db = urlsplit(url)
    if db.hostname not in ("127.0.0.1", "localhost", "::1") or not db.path.endswith("_test") or db.query:
        raise RuntimeError("Expected a local test database in .env.example")
    schema = "nerveboard_smoke_" + uuid.uuid4().hex
    # Both libpq and SQLx use only this schema, including for server migrations.
    url += f"?options=-c%20search_path%3D{schema}"

    def sql(statement):
        return subprocess.check_output(
            ["psql", "-XqwAt", "-v", "ON_ERROR_STOP=1", "-d", url, "-c", statement],
            text=True, timeout=5,
        ).strip()

    sql(f"CREATE SCHEMA {schema}")
    try:
        with child(SERVER, NERVEBOARD_BIND="127.0.0.1:0", DATABASE_URL=url,
                   NERVEBOARD_ALLOW_REGISTRATION="true", RUST_LOG="nerveboard_server=info") as server:
            # The OS assigns the port. Only use the address announced by this child.
            for line in server.stdout:
                address = re.search(r"127\.0\.0\.1:(\d+)", line)
                if "Nervboard listening" in line and address:
                    break
            else:
                raise RuntimeError("Server exited before announcing its address")
            if sql("SELECT current_schema() WHERE to_regclass('pages') IS NOT NULL") != schema:
                raise RuntimeError("Server did not migrate the isolated schema")
            yield address.group()
    finally:
        sql(f"SET client_min_messages=warning; DROP SCHEMA {schema} CASCADE")


def seed_page(address):
    token = None

    def api(path, *, method=None, **fields):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        conn = http.client.HTTPConnection(address, timeout=5)
        try:
            body = json.dumps(fields).encode() if fields else None
            conn.request(method or ("POST" if fields else "GET"), "/api/v1/" + path, body, headers)
            response = conn.getresponse()
            data = response.read()
            if not 200 <= response.status < 300:
                raise RuntimeError(f"{path} returned HTTP {response.status} {data.decode()}")
            return json.loads(data) if data else None
        finally:
            conn.close()

    token = api("auth/register", display_name="Алина Орлова", email=EMAIL, password=PASSWORD)["token"]
    workspace = api("workspaces", name="Студия")
    space = api(f"workspaces/{workspace['id']}/spaces", name="Запуск")
    page = api(f"spaces/{space['id']}/pages", title="План встречи")
    return api, space, page


def seed(address):
    api, space, page = seed_page(address)
    base = f"spaces/{space['id']}"
    issue = api(f"{base}/issues", title="Согласовать макет", status="in_progress")
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    if api(f"{base}/issues") != [issue] or api(f"{base}/board") != [card]:
        raise RuntimeError("Issue or board card did not round-trip")

    def snapshot():
        return api(f"pages/{page['id']}")

    if snapshot() != {"page": page, "update": []}:
        raise RuntimeError("Expected an empty note")
    return snapshot


def exercise(client, snapshot, screens):
    def command(line):
        action = "type" if line.startswith("type ") else line
        print(line, file=client.stdin, flush=True)
        reply = client.stdout.readline()
        if not reply:
            raise RuntimeError(f"Kit driver closed stdout during {action}")
        result = json.loads(reply)
        if not result["ok"]:
            raise RuntimeError(f"Kit {action} failed with {result['error']}")
        return result

    def screenshot(name):
        path = screens / f"{name}.png"
        command("frame 3")
        result = command(f"screenshot {path}")
        with (ROOT / path).open("rb") as file:
            header = file.read(24)
        expected = tuple(round(windows[0][axis] * result["scale"]) for axis in ("width", "height"))
        if (not header.startswith(b"\x89PNG\r\n\x1a\n") or len(header) != 24
                or struct.unpack(">II", header[16:]) != expected or min(expected) < 600):
            raise RuntimeError(f"Invalid screenshot {path}")
        print(f"{path} ({result['width']} × {result['height']})")

    def ready(selector, value=None):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            found = command(f"find {selector}")["elements"]
            if len(found) == 1 and found[0]["visible"] and not found[0]["disabled"]:
                if value is None or found[0]["value"] == value:
                    return
            command("wait 100")
        screenshot("failure")
        raise RuntimeError(f"Timed out waiting for {selector}, last result {found}")

    windows = command("windows")["windows"]
    if len(windows) != 1 or windows[0]["denied"] or windows[0]["visible"]:
        raise RuntimeError(f"Expected one hidden, controllable Kit window, got {windows}")
    ready("id:login-email")
    screenshot("01-login")
    command("click id:login-email")
    command(f"type {EMAIL}")
    ready("id:login-email", EMAIL)
    command("click id:login-password")
    command(f"type {PASSWORD}")
    command("click id:login-submit")
    ready("id:undo")  # Enabled once the editor has received its WebSocket snapshot.
    ready(NOTE_INPUT)
    command("click id:editor")
    command(f"type {TEXT}")
    ready(NOTE_INPUT, TEXT)
    deadline = time.monotonic() + 8
    revision = 0
    while time.monotonic() < deadline:
        note = snapshot()
        # Typing can generate several changes. Wait for a stable nonempty snapshot.
        if revision > 0 and note["page"]["revision"] == revision and note["update"]:
            break
        revision = note["page"]["revision"]
        command("wait 200")
    else:
        screenshot("failure")
        raise RuntimeError("Note did not finish syncing")
    ready(NOTE_INPUT, TEXT)
    screenshot("02-editor")
    for tab, control, name in [("tasks", "new-in-column-2", "03-tasks"),
                               ("board", "board-issue", "04-board"),
                               ("tools", "NervBot", "05-tools")]:
        command(f"click id:nav-{tab}")
        ready(f"id:{control}")
        screenshot(name)
        for error in ("dismiss-error", "tasks-reload", "board-retry"):
            if command(f"find id:{error}")["count"]:
                raise RuntimeError(f"Unexpected {error} in {tab}")
    command("click id:nav-notes")
    ready(NOTE_INPUT, TEXT)
    command("quit")
    if client.wait(timeout=4) != 0:
        raise RuntimeError("Desktop exited with an error")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server-only", action="store_true", help="Verify isolated API fixtures without GPUI")
    args = parser.parse_args()
    if not args.server_only:
        # A regular build ignores GPUI_KIT_DRIVER and could activate on launch.
        with CLIENT.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as binary:
            if sys.platform != "darwin" or binary.find(b"GPUI_KIT_DRIVER_FOREGROUND") < 0:
                raise RuntimeError("Use a macOS debug build with the native-tests feature")

    def abort(signum, frame):
        raise RuntimeError("60 second timeout" if signum == signal.SIGALRM else "Terminated")

    signal.signal(signal.SIGALRM, abort)
    signal.signal(signal.SIGTERM, abort)
    signal.alarm(60)
    with isolated_server() as address, tempfile.TemporaryDirectory() as data:
        snapshot = seed(address)
        if not args.server_only:
            screens = Path("target/screens") / ("native-" + uuid.uuid4().hex[:8])
            with child(CLIENT, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=data,
                       GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1440x900",
                       NO_PROXY="127.0.0.1", no_proxy="127.0.0.1") as client:
                exercise(client, snapshot, screens)
    print("Server fixtures passed" if args.server_only else "Native smoke passed")


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"native-smoke failed — {error}")
