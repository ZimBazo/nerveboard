#!/usr/bin/env python3
"""Disconnect just one native editor, then check the oversized undo recovery UI."""
import json
import sys
import threading
import time
import uuid
from importlib import import_module
from pathlib import Path

from websockets.sync.client import connect

sys.dont_write_bytecode = True
proxy = import_module("native-issue-create")
duo, smoke = proxy.duo, proxy.smoke


def expect(ui, expected):
    # Avoid logging an entire 276 KiB document on mismatch.
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        actual = ui.ready(smoke.NOTE_INPUT)
        if actual == expected:
            return
        ui.command("wait 100")
    raise RuntimeError(f"{ui.name}: expected {len(expected)} chars, got {len(actual)}")


def reconnect(a, b, offline, snapshot):
    for ui in (a, b):
        ui.login()
        ui.ready("id:undo")
    a.append("Встреча")
    expect(b, "Встреча")
    offline.set()
    try:
        b.command("wait 500")
        b.append(" Б")
        expect(b, "Встреча Б")
        a.click("editor")
        a.command("key cmd-left")
        a.insert("А ")
        a.reply()
        expect(a, "А Встреча")
        for _ in range(50):
            if snapshot()["page"]["revision"] == 2:
                break
            a.command("wait 100")
        else:
            raise RuntimeError("Online edit was not committed")
        expect(b, "Встреча Б")
        b.capture("01-offline")
    finally:
        offline.clear()
    merged = "А Встреча Б"
    for ui in (a, b):
        expect(ui, merged)
    saved = snapshot()
    if saved["page"]["revision"] != 3:
        raise RuntimeError("Expected exactly three committed edits")
    for ui in (a, b):
        ui.logout()
        ui.login()
        ui.ready("id:undo")
        expect(ui, merged)
    if snapshot() != saved:
        raise RuntimeError("Unexpected replay after sign-in")
    print("Offline and online edits merged exactly once and survived sign-in")


def oversized(a, b, snapshot, endpoint, token):
    a.click("editor")
    a.command("key cmd-a backspace")
    expect(b, "")
    # Kit types one key per character. Seed three independent Yjs V1 inserts
    # through the real socket instead of driving 282624 keystrokes.
    chunk = ("x" * 63 + "\n") * (92 * 16)
    size = len(chunk)
    length = [128 | (size & 127), 128 | ((size >> 7) & 127), size >> 14]
    with connect(endpoint, additional_headers={"Authorization": f"Bearer {token}"},
                 proxy=None, max_size=4 << 20) as ws:
        if json.loads(ws.recv(timeout=5))["type"] != "snapshot":
            raise RuntimeError("Missing initial socket snapshot")
        for client in range(1, 4):
            update = [1, 1, client, 0, 4, 0, 0, 1, *length, *chunk.encode(), 0]
            change = str(uuid.uuid4())
            ws.send(json.dumps(dict(type="push", change_id=change, update=update)))
            if json.loads(ws.recv(timeout=10)).get("change_id") != change:
                raise RuntimeError("Server did not acknowledge fixture")
            text = chunk * client
            expect(a, text)
            expect(b, text)
    a.command("wait 750")
    a.click("editor")
    a.command("key cmd-a backspace")
    expect(b, "")
    deleted = snapshot()
    a.command("key cmd-z")
    a.ready("id:copy-local-note")
    expect(a, text)
    a.capture("02-local-undo")
    expect(b, "")
    a.click("revert-local-note")
    expect(a, "")
    if snapshot() != deleted:
        raise RuntimeError("Oversized undo modified the server snapshot")
    print(f"Recovered {len(text.encode())} bytes locally, server and peer stayed empty")


def main():
    screens = Path("target/screens/recovery") / uuid.uuid4().hex[:8]
    offline = threading.Event()
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        api, space, page = smoke.seed_page(address)
        email, password = "peer@example.test", uuid.uuid4().hex
        api("auth/register", display_name="Борис", email=email, password=password)
        for base in (f"workspaces/{space['workspace_id']}", f"spaces/{space['id']}"):
            api(f"{base}/members", email=email, role="member")

        def snapshot():
            return api(f"pages/{page['id']}")

        with proxy.dropping_proxy(address, offline) as (endpoint, _), \
             duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as a, \
             duo.window(binary, endpoint, screens, "peer", email, password) as b:
            reconnect(a, b, offline, snapshot)
            token = api("auth/login", email=smoke.EMAIL, password=smoke.PASSWORD)["token"]
            oversized(a, b, snapshot, f"ws://{address}/api/v1/pages/{page['id']}/sync", token)
    print(f"Native recovery passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
