#!/usr/bin/env python3
"""Crash a pinned synthetic client after commit, then observe its exact SQLite replay.

Requires separate authorization for hidden GPUI windows and an owned test database.
The proxy forwards original frames only. It never sends the first Applied.
"""
import json
import queue
import sys
import time
from concurrent.futures import Future
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note

recovery = import_module("native-recovery")
switch = import_module("native-server-switch")
duo, smoke = recovery.duo, recovery.smoke
TEXT = "Я"  # One Kit scalar, one command, one Push.


def read_frame(stream, *, masked):
    """The two Rust endpoints send single FIN text frames. Keep the wire bytes intact."""
    def take(size):
        data = stream.read(size)  # Buffered streams span TCP segments and retain read-ahead.
        if len(data) != size:
            raise RuntimeError("Truncated sync frame")
        return data

    header = take(2)
    if header[0] != 0x81 or bool(header[1] & 128) != masked:
        raise RuntimeError("Expected an unfragmented sync text frame in the correct direction")
    size = header[1] & 127
    if size == 126:
        header += take(2)
        size = int.from_bytes(header[-2:], "big")
    elif size == 127:
        raise RuntimeError("Unexpected large frame in single-scalar fixture")
    key = take(4) if masked else b""
    payload = take(size)
    text = bytes(b ^ key[i % 4] for i, b in enumerate(payload)) if masked else payload
    message = json.loads(text.decode("utf-8"))
    if not isinstance(message, dict):
        raise RuntimeError("Expected a sync message")
    return header + key + payload, message


def check_bytes(update):
    if not isinstance(update, list) or not update or any(type(b) is not int or not 0 <= b <= 255 for b in update):
        raise RuntimeError("Expected nonempty original v1 bytes")


def read_push(client, original=None):
    wire, push = read_frame(client.rfile, masked=True)
    if set(push) != {"type", "change_id", "update"} or push["type"] != "push":
        raise RuntimeError("Expected a client Push")
    canonical_uuid(push["change_id"])
    check_bytes(push["update"])
    if original is not None and push != original:
        raise RuntimeError("Restart changed the queued ID or bytes")
    return wire, push


class SyncRelay:
    """Arm exactly one subscription per login; a reconnect is never a restart."""
    allow_reset = False

    def __init__(self):
        self.expected = queue.SimpleQueue()
        self.events = queue.SimpleQueue()
        self.release = Future()

    def wait(self, event):
        try:
            actual, value = self.events.get(timeout=8)
        except queue.Empty:
            raise RuntimeError(f"Timed out waiting for relay {event}") from None
        if actual == "failed":
            raise RuntimeError("Unexpected subscription or sync relay failure") from value
        if actual != event:
            raise RuntimeError(f"Expected relay {event}, observed {actual}")
        return value

    def check_open(self):
        if not self.events.empty():
            raise RuntimeError("Premature disconnect or unexpected subscription")

    def __call__(self, client, upstream):
        try:
            snapshot, phase = self.expected.get_nowait()
            if client.path != f"/api/v1/pages/{snapshot['page']['id']}/sync":
                raise RuntimeError("Wrong subscription page")
            with upstream as peer, peer.makefile("rb") as server:
                # The upgrade response and Snapshot can arrive in a single read.
                headers = server.readline(8192)
                if not headers.startswith(b"HTTP/1.1 101 "):
                    raise RuntimeError("Server did not upgrade the page socket")
                while not headers.endswith(b"\r\n\r\n"):
                    line = server.readline(8192)
                    if not line or len(headers) + len(line) > 16384:
                        raise RuntimeError("Invalid WebSocket upgrade response")
                    headers += line
                client.wfile.write(headers)
                wire, opened = read_frame(server, masked=False)
                if opened != dict(type="snapshot", snapshot=snapshot):
                    raise RuntimeError("Page socket did not open on the expected HTTP snapshot")
                check_bytes(opened["snapshot"]["update"])
                client.wfile.write(wire)

                self.exchange(client, peer, server, phase)
                # Drain through client EOF. Even a buffered extra Push is a failure.
                try:
                    if client.rfile.read(1):
                        raise RuntimeError("Unexpected additional client frame")
                except ConnectionResetError:
                    if not self.allow_reset:
                        raise
            self.events.put(("closed", None))
        except Exception as error:
            self.events.put(("failed", error))


class AckRelay(SyncRelay):
    allow_reset = True  # The first client is killed with its socket open.

    def exchange(self, client, peer, server, original):
        wire, push = read_push(client, original)
        peer.sendall(wire)
        wire, applied = read_frame(server, masked=False)
        check_bytes(applied.get("update"))
        if type(applied.get("revision")) is not int or applied != dict(push, type="applied", revision=1):
            raise RuntimeError("Expected Applied for the exact Push at revision 1")
        self.events.put(("held", dict(push=push, applied=applied)))
        if original is not None:
            self.release.result(timeout=10)
            client.wfile.write(wire)
            self.events.put(("forwarded", None))


def pending_view(ui, *, restarted, text=TEXT):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        state = recovery.read_observation(ui)
        if state["error"] is not None or state["held"] or state["unsubmitted"]:
            raise RuntimeError("Refused or held input while awaiting ACK")
        if (state["ready"] and state["connected"] and state["writable"] and state["pending"] == len(text)
                and state["blocks"] == [smoke.paragraph(text)]):
            if state["can_undo"] == restarted or state["can_redo"]:
                raise RuntimeError("Unexpected personal history before ACK")
            return state
        ui.command("wait 100")
    raise RuntimeError("Missing exact pending view before server response")


def check_durable(disk, push, saved):
    changes = disk["changes"]
    if (len(changes) != 1 or changes[0]["rejected"] or disk["recorded_held"] or disk["draft"] is not None
            or changes[0]["id"] != push["change_id"] or changes[0]["update"] != push["update"]
            or disk["snapshot"] != saved["update"]):
        raise RuntimeError("Exited writer did not retain the exact unconfirmed packet and snapshot")


def exercise(binary, endpoint, api, page, page_changes, relay):
    run = binary.parent.parent
    screens = run / "screens"
    url = smoke.identity.local_url("http://" + endpoint)
    user = canonical_uuid(api("me")["id"])
    page_id = canonical_uuid(page["id"])

    def snapshot():
        current = api(f"pages/{page_id}")
        check_bytes(current["update"])
        if type(current["page"]["revision"]) is not int:
            raise RuntimeError("Expected an integer page revision")
        return current

    initial = snapshot()
    if initial["page"] != page or page["revision"] != 0 or page_changes():
        raise RuntimeError("Expected a fresh page and empty server log")
    with duo.window(binary, endpoint, screens, "writer", smoke.EMAIL, smoke.PASSWORD, kill_on_exit=True) as first:
        profile = first.profile
        switch.check_start(first, url)
        relay.expected.put((initial, None))
        first.login()
        switch.opened_note(first)
        first.at_end()
        first.command(f'type "{TEXT}"')
        original = relay.wait("held")
        push = original["push"]
        saved, rows = snapshot(), page_changes()
        if (saved["page"] != dict(page, revision=1) or saved["update"] == initial["update"]
                or rows != [[page_id, user, 1, push["change_id"], bytes(push["update"]).hex()]]):
            raise RuntimeError("Missing unique committed server change before crash")
        pending = pending_view(first, restarted=False)
        first.capture("01-before-crash")
        relay.check_open()
    relay.wait("closed")

    def disk(phase):
        switch.check_saved(profile, url)
        return recovery.disk_evidence(profile, endpoint, user, page_id, writer_closed=True,
                                      wal_copy=run / f"disk-evidence-{profile.name}-{phase}-ack")

    before = disk("before")
    check_durable(before, push, saved)
    # Preserve crash evidence before the client can reopen or checkpoint its WAL.
    (run / "before-ack.json").write_text(json.dumps(dict(
        pid=first.proc.pid, exit=first.proc.returncode, initial=initial, withheld=original,
        pending=pending, snapshot=saved, rows=rows, disk=before), indent=2) + "\n")

    def unchanged():
        current, log = snapshot(), page_changes()
        if current != saved or log != rows:
            raise RuntimeError("Retry changed the committed snapshot or server log")
        return current, log

    with duo.window(binary, endpoint, screens, "writer", smoke.EMAIL, smoke.PASSWORD, profile=profile) as second:
        switch.check_start(second, url)
        relay.expected.put((saved, push))
        second.login()
        retry = relay.wait("held")
        restored = pending_view(second, restarted=True)
        unchanged()
        second.capture("02-replayed-pending")
        relay.check_open()
        relay.release.set_result(None)
        relay.wait("forwarded")
        synced = note(second, [TEXT], ids=["p"])
        if synced["can_undo"] or synced["can_redo"]:
            raise RuntimeError("Replay created personal history")
        second.capture("03-acknowledged")
    relay.wait("closed")
    after = disk("after")
    if after != dict(before, changes=[]):
        raise RuntimeError("ACK must remove only the pending change, preserving local snapshot and version")
    final, log = unchanged()
    return dict(pid=second.proc.pid, exit=second.proc.returncode, forwarded=retry,
                restored=restored, synced=synced, snapshot=final, rows=log, disk=after)


def main():
    with duo.pinned_client() as binary, smoke.isolated_server(with_changes=True) as (address, page_changes):
        run = binary.parent.parent
        api, _, page = smoke.seed_page(address)
        relay = AckRelay()
        with recovery.proxy.dropping_proxy(address, relay=relay) as (endpoint, _):
            try:
                proof = exercise(binary, endpoint, api, page, page_changes, relay)
            finally:
                relay.release.cancel()  # An aborted observation must never release an ACK.
        if not relay.events.empty():  # All proxy workers have joined.
            raise RuntimeError("Unexpected additional sync activity")
        (run / "after-ack.json").write_text(json.dumps(proof, indent=2) + "\n")
    print(f"Native restart before ACK passed; artifacts: {run}")


if __name__ == "__main__":
    main()
