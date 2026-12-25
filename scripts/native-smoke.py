#!/usr/bin/env python3
"""Exercise a background macOS GPUI window with the Kit stdin driver.

Requires explicit authorization for GUI/DB runtime, an owned synthetic test DB,
psql and scripts/package-macos.sh --test-identity (not a product/native-tests app).

Artifacts and profiles stay in a new target/native-runs/<unique>/ namespace.
"""

import argparse
import http.client
import json
import os
import re
import signal
import struct
import subprocess
import sys
import time
import uuid
from contextlib import contextmanager
from pathlib import Path
from urllib.parse import urlsplit
import native_identity as identity


ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug"  # Never select a server binary from another checkout via env.
CLIENT = identity.CLIENT
SERVER = BIN / "nerveboard-server"
EMAIL = "alina@example.test"
PASSWORD = uuid.uuid4().hex[:16]
TEXT = "Встреча команды в пятницу"
NOTE_INPUT = 'id:block-note-surface label:"Текст заметки" within=editor'
NOTE_STATE = 'id:block-note-state within=block-note-surface'


@contextmanager
def child(binary, *, mock=None, keychain=False, **settings):
    if keychain:
        identity.legacy_keychain_refusal()
    binary = Path(binary)
    if binary == SERVER:
        if mock is not None or keychain:
            raise RuntimeError("Server helper cannot receive client mock/Keychain capabilities")
        env = {k: v for k, v in os.environ.items() if not k.startswith(("NERVBOT_", "PG"))}
        env.update(settings)
    else:
        env = identity.launch_environment(settings, mock=mock, keychain=keychain)
        identity.verify_pinned_client(binary)
        profile = Path(env["NERVEBOARD_DATA_DIR"])
        run = binary.parent.parent
        if not profile.is_relative_to(run) or profile.relative_to(run).parts[0] in ("artifact", "screens"):
            raise RuntimeError("Explicit client profile must belong to the pinned artifact's run")
    with subprocess.Popen([binary], cwd=ROOT, env=env, start_new_session=True,
                          stderr=subprocess.DEVNULL if keychain else None,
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
                    proc.wait(timeout=2)  # Reap before an explicit profile may be reused on restart.


def canonical_uuid(value):
    try:
        if not isinstance(value, str) or str(uuid.UUID(value)) != value:
            raise ValueError()
    except ValueError:
        raise RuntimeError("Expected a canonical UUID") from None
    return value


def paragraph(text):
    return dict(id="p", text=text, tasks=[], kind="paragraph", number=None, bold=[])


def utf16_boundary(encoded, offset):
    # The string is valid UTF-16LE. Only the low surrogate can split a scalar.
    return (type(offset) is int and 0 <= offset <= len(encoded) // 2
            and (2 * offset == len(encoded) or not 0xDC <= encoded[2 * offset + 1] <= 0xDF))


def parse_note_state(element):
    """Validate the painted projection, including terminal states used by recovery."""
    try:
        state = json.loads(element["label"])
        if state["protocol"] != "block-surface-v1" or not isinstance(state["blocks"], list):
            raise ValueError()
        ids = set()
        number = 0
        for block in state["blocks"]:
            if (set(block) != {"id", "text", "tasks", "kind", "number", "bold"}
                    or not isinstance(block["id"], str) or not block["id"] or block["id"] in ids
                    or not isinstance(block["text"], str) or not isinstance(block["tasks"], list)
                    or not isinstance(block["bold"], list)):
                raise ValueError()
            ids.add(block["id"])
            if block["kind"] == "numbered":
                number += 1
                if type(block["number"]) is not int or block["number"] != number:
                    raise ValueError()
            else:
                number = 0
                if (block["kind"] not in ("paragraph", "heading", "heading2", "bulleted", "unchecked", "checked")
                        or block["number"] is not None):
                    raise ValueError()
            text = block["text"].encode("utf-16-le")
            # The model coalesces adjacent runs. Offsets are local to this block.
            previous = -1
            for span in block["bold"]:
                if (not isinstance(span, dict) or set(span) != {"start", "end"}
                        or not utf16_boundary(text, span["start"]) or not utf16_boundary(text, span["end"])
                        or not previous < span["start"] < span["end"]):
                    raise ValueError()
                previous = span["end"]
            # Markers are embedded UUIDs at UTF-16 positions, not [[issue:...]] tokens.
            previous = -1
            for offset, task in block["tasks"]:
                canonical_uuid(task)
                if (type(offset) is not int or offset <= previous
                        or text[2*offset:2*offset+2] != b"\xfc\xff"):
                    raise ValueError()
                previous = offset
        selection = state["selection"]
        projection = "\n".join(b["text"] for b in state["blocks"]).encode("utf-16-le")
        if (type(selection["reversed"]) is not bool
                or not all(utf16_boundary(projection, selection[k]) for k in ("start", "end"))
                or selection["start"] > selection["end"]):
            raise ValueError()
        group = state["group"]
        if not isinstance(group, list):
            raise ValueError()
        if group:
            order = [block["id"] for block in state["blocks"]]
            first = order.index(group[0])
            if (order[first:first + len(group)] != group or selection["start"] != selection["end"]
                    or selection["reversed"] or state["unsubmitted"] or not state["ready"]):
                raise ValueError()
        for key in ("ready", "connected", "writable", "unsubmitted", "can_undo", "can_redo"):
            if not isinstance(state[key], bool):
                raise ValueError()
        if (any(type(state[k]) is not int or state[k] < 0 for k in ("pending", "held"))
                or state["held"] > state["pending"]
                or state["error"] is not None and not isinstance(state["error"], str)):
            raise ValueError()
        return state
    except (KeyError, TypeError, ValueError, OverflowError):
        raise RuntimeError("Missing/invalid native-tests BlockSurface observation; no Textarea fallback") from None


def read_note_state(element):
    state = parse_note_state(element)
    if state["unsubmitted"] or state["held"] or state["error"] is not None:
        raise RuntimeError("BlockSurface refused input or holds unsent changes; scenario cannot continue")
    return state


class Window:
    """Shared reader and real driver inputs for the core scenarios."""
    def __init__(self, proc, screens, name, email, password):
        self.proc, self.name = proc, name
        self.screens = identity.output_path(screens) if screens is not None else None
        self.email, self.password = email, password
        if self.screens is not None:
            self.screens.mkdir(parents=True, exist_ok=True)
        windows = self.command("windows")["windows"]
        if len(windows) != 1 or windows[0]["visible"] or windows[0]["denied"]:
            raise RuntimeError("Expected one hidden, controllable Kit window")
        self.window = windows[0]

    def send(self, line):
        print(line, file=self.proc.stdin, flush=True)

    def reply(self):
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError(f"{self.name} driver closed stdout")
        result = json.loads(line)
        if not result["ok"]:
            # Do not echo input commands or document/credential contents in diagnostics.
            raise RuntimeError(f"{self.name} driver command failed")
        return result

    def command(self, line):
        self.send(line)
        return self.reply()

    def capture(self, phase):
        if self.screens is None:  # Includes automatic captures on selector timeout.
            return
        if any(Path(part).name != part for part in (phase, self.name)):
            raise RuntimeError("Screenshot name must not contain a path")
        self.command("frame 3")
        path = identity.output_path(self.screens / f"{phase}-{self.name}.png")
        result = self.command(f"screenshot {json.dumps(str(path), ensure_ascii=False)}")
        with path.open("rb") as image:
            header = image.read(24)
            expected = tuple(round(self.window[axis] * result["scale"]) for axis in ("width", "height"))
            if (not header.startswith(b"\x89PNG\r\n\x1a\n") or len(header) != 24
                    or struct.unpack(">II", header[16:]) != expected or min(expected) < 600):
                raise RuntimeError(f"Invalid screenshot {path}")

    def element(self, selector, *values):
        if selector in (NOTE_INPUT, NOTE_STATE) and values:
            raise RuntimeError("BlockSurface is not an Input.value; use note_blocks()")
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            found = self.command(f"find {selector}")["elements"]
            if len(found) == 1 and found[0]["visible"] and not found[0]["disabled"]:
                if not values or found[0]["value"] in values:
                    return found[0]
            self.command("wait 100")
        self.capture("failure")
        raise RuntimeError(f"{self.name} timed out waiting for {selector} (matches={len(found)})")

    def ready(self, selector, *values):
        return self.element(selector, *values).get("value")

    def click(self, field):
        self.click_selector(f"id:{field}")

    def click_selector(self, selector):
        self.element(selector)
        self.command(f"click {selector}")

    def fill(self, field, text):
        self.click(field)
        self.command("type " + json.dumps(text, ensure_ascii=False))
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

    def note_blocks(self, expected=None, *, ids=None):
        self.element(NOTE_INPUT)
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            state = read_note_state(self.element(NOTE_STATE))
            blocks = state["blocks"]
            if (state["ready"] and state["writable"]
                    and state["connected"] and state["pending"] == 0
                    and (expected is None or [b["text"] for b in blocks] == list(expected))
                    and (ids is None or [b["id"] for b in blocks] == list(ids))):
                return state
            self.command("wait 100")
        self.capture("failure")
        raise RuntimeError(f"{self.name} timed out waiting for block content/order: "
                           f"ready={state['ready']}, connected={state['connected']}, "
                           f"pending={state['pending']}, blocks={len(blocks)}")

    def at_start(self):
        self.click_selector(NOTE_INPUT)
        self.command("key cmd-a left")  # Collapse select-all to document start through real callbacks.

    def at_end(self):
        self.click_selector(NOTE_INPUT)
        self.command("key cmd-a right")

    def insert(self, text):
        self.send("type " + json.dumps(text, ensure_ascii=False))

    def append(self, text):
        if any(char in text for char in "\n\r\t"):
            raise RuntimeError("Use explicit structural keys, not multiline driver typing")
        state = self.note_blocks()
        expected = [block["text"] for block in state["blocks"]]
        ids = [block["id"] for block in state["blocks"]]
        if not expected:
            raise RuntimeError("Core scenario requires an existing visible paragraph")
        self.at_end()
        # Kit `type` dispatches one native callback per scalar, not one undo step.
        # One driver burst, no per-scalar ACK/paint pacing and no stale retry.
        self.insert(text)
        self.reply()
        expected[-1] += text
        self.note_blocks(expected, ids=ids)


@contextmanager
def isolated_server(*, with_changes=False):
    url = test_database_url()
    schema = "nerveboard_smoke_" + uuid.uuid4().hex
    # Both libpq and SQLx use only this schema, including for server migrations.
    url += f"?options=-c%20search_path%3D{schema}"

    def sql(statement):
        return subprocess.check_output(
            ["psql", "-XqwAt", "-v", "ON_ERROR_STOP=1", "-d", url, "-c", statement],
            text=True, timeout=5,
            # PGHOSTADDR/PGSERVICE must not redirect a validated loopback URL.
            env={key: value for key, value in os.environ.items() if not key.startswith("PG")},
        ).strip()

    def page_changes():
        # Observe the entire isolated log, including any duplicate under another ID.
        rows = sql("SELECT json_build_array(page_id,author_id,revision,change_id,encode(update_data,'hex')) "
                   f"FROM {schema}.page_changes ORDER BY page_id,revision")
        return [json.loads(row) for row in rows.splitlines()]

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
            yield (address.group(), page_changes) if with_changes else address.group()
    finally:
        sql(f"SET client_min_messages=warning; DROP SCHEMA {schema} CASCADE")


def test_database_url():
    """Select and validate before any SQL; an invalid env value never falls back."""
    url = os.environ.get("TEST_DATABASE_URL")
    if url is None:
        config = (ROOT / ".env.example").read_text()
        url = next((s.partition("=")[2] for s in config.splitlines() if s.startswith("TEST_DATABASE_URL=")), "")
    message = "TEST_DATABASE_URL must be a loopback PostgreSQL URL naming a database ending in _test, without query or fragment"
    try:
        db = urlsplit(url)
        valid = (db.scheme in ("postgres", "postgresql")
                 and db.hostname in ("127.0.0.1", "localhost", "::1")
                 and (db.port is None or 0 < db.port <= 65535)
                 and re.fullmatch(r"/[A-Za-z0-9_]+_test", db.path)
                 and "?" not in url and "#" not in url
                 and not any(char.isspace() or ord(char) < 32 for char in url))
    except ValueError:
        raise RuntimeError(message) from None
    if not valid:
        raise RuntimeError(message)
    return url


def seed_page(address, *, password=PASSWORD, email=EMAIL):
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

    token = api("auth/register", display_name="Алина Орлова", email=email, password=password)["token"]
    workspace = api("workspaces", name="Студия")
    space = api(f"workspaces/{workspace['id']}/spaces", name="Запуск")
    page = api(f"spaces/{space['id']}/pages", title="План встречи")
    return api, space, page


def seed(address, *, password=PASSWORD):
    api, space, page = seed_page(address, password=password)
    base = f"spaces/{space['id']}"
    issue = api(f"{base}/issues", title="Согласовать макет", status="in_progress")
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    if api(f"{base}/issues") != [issue] or api(f"{base}/board") != [card]:
        raise RuntimeError("Issue or board card did not round-trip")

    def snapshot():
        return api(f"pages/{page['id']}")

    initial = snapshot()
    update = initial.get("update")
    # B4 opens empty storage as the common v1 paragraph without writing a revision.
    # The checked BlockSurface observation below verifies its decoded content/ID.
    if (initial.get("page") != page or page.get("revision") != 0
            or not isinstance(update, list) or not update
            or any(type(byte) is not int or not 0 <= byte <= 255 for byte in update)):
        raise RuntimeError("Expected revision 0 and a nonempty v1 initial snapshot")
    return snapshot


def exercise(client, snapshot, screens):
    ui = Window(client, screens, "smoke", EMAIL, PASSWORD)
    ui.ready("id:login-email")
    ui.capture("01-login")
    ui.login()
    initial = ui.note_blocks([""], ids=["p"])
    if initial["can_undo"] or initial["can_redo"] or initial["blocks"][0]["tasks"]:
        raise RuntimeError("A freshly opened note must have the common empty paragraph and no history")
    ui.append(TEXT)
    state = ui.note_blocks([TEXT])
    ids = [b["id"] for b in state["blocks"]]
    note = snapshot()
    if not note["update"] or note["page"]["revision"] <= 0:
        raise RuntimeError("No acknowledged server snapshot after native input")
    ui.capture("02-editor")
    for tab, control, name in [("tasks", "new-in-column-2", "03-tasks"),
                               ("board", "board-issue", "04-board"),
                               ("tools", "NervBot", "05-tools")]:
        ui.click(f"nav-{tab}")
        ui.ready(f"id:{control}")
        ui.capture(name)
        for error in ("dismiss-error", "tasks-reload", "board-retry"):
            if ui.command(f"find id:{error}")["count"]:
                raise RuntimeError(f"Unexpected {error} in {tab}")
    ui.click("nav-notes")
    ui.note_blocks([TEXT], ids=ids)
    ui.command("quit")
    if client.wait(timeout=4) != 0:
        raise RuntimeError("Desktop exited with an error")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server-only", action="store_true", help="Verify isolated API fixtures without GPUI")
    args = parser.parse_args()
    run = identity.create_run()
    binary = identity.pin_client(run) if not args.server_only else None

    def abort(signum, frame):
        raise RuntimeError("60 second timeout" if signum == signal.SIGALRM else "Terminated")

    signal.signal(signal.SIGALRM, abort)
    signal.signal(signal.SIGTERM, abort)
    signal.alarm(60)
    try:
        with isolated_server() as address:
            snapshot = seed(address)
            if not args.server_only:
                data = identity.profile_path(run / "client-smoke")
                data.mkdir(exist_ok=False)
                with child(binary, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=str(data),
                           GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1440x900") as client:
                    exercise(client, snapshot, run / "screens")
    finally:
        signal.alarm(0)
    print("Server fixtures passed" if args.server_only else "Native smoke passed")


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"native-smoke failed — {error}")
