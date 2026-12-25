#!/usr/bin/env python3
"""Observe a real write refusal and the entire held FIFO across native restarts.

Requires separately authorized hidden GPUI and an owned synthetic test database.
Only the pinned client writes SQLite. Only the server generates the refusal.
"""
import json
import sys
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid

ack = import_module("native-recovery-before-ack")
recovery, switch = ack.recovery, ack.switch
duo, smoke = recovery.duo, recovery.smoke
TEXT = "Да!"  # Three native scalar callbacks: head and two following changes.
DENIED = "This page is read-only"


class RefusalRelay(ack.SyncRelay):
    def exchange(self, client, peer, server, phase):
        if phase == "queued":
            # Keep the head away from the server until we have a closed-writer baseline.
            _, push = ack.read_push(client)
            self.events.put(("withheld", push))
        elif phase == "reopened":
            # SyncRelay reads all the way to EOF and rejects even one extra byte.
            self.events.put(("snapshot", None))
        else:
            wire, push = ack.read_push(client, phase)
            self.events.put(("replay", push))
            self.release.result(timeout=10)  # Owner has committed the viewer role.
            peer.sendall(wire)
            wire, reply = ack.read_frame(server, masked=False)
            if reply != dict(type="error", error=dict(code="forbidden", message=DENIED)):
                raise RuntimeError("Expected the server's read-only Push refusal")
            client.wfile.write(wire)
            self.events.put(("forwarded", reply))


def check_queued(disk, push, initial):
    changes = disk["changes"]
    if (len(changes) != len(TEXT) or disk["recorded_held"] or disk["draft"] is not None
            or any(c["rejected"] for c in changes) or disk["snapshot"] == initial["update"]
            or changes[0]["id"] != push["change_id"] or changes[0]["update"] != push["update"]):
        raise RuntimeError("Expected the exact unsent head, full FIFO and a new local snapshot")


def check_refused(queued, disk):
    head, *tail = queued["changes"]
    held = [dict(head, rejected=True), *tail]
    if disk != dict(queued, changes=held, recorded_held=held, draft=TEXT):
        raise RuntimeError("Only the head rejection and complete readable draft may change")


def held_view(ui, *, reopened):
    count = len(TEXT)
    # PauseBlocks and DraftSaved are separate events. Wait for the latter.
    label = recovery.held_label(count, count, True)
    ui.ready(f'id:note-live-state label:"{label}"')
    ui.ready('role:button id:local-draft label:"Скопировать черновик LiveNote"')
    state = recovery.held_observation(ui, ["" if reopened else TEXT], ids=["p"], tasks=[],
                                      pending=count, held=count, durable=True)
    reason = "Block queue held: recorded server refusal" if reopened else f"forbidden: {DENIED}"
    if state["error"] != reason or state["can_undo"] or state["can_redo"]:
        raise RuntimeError("Expected a stopped editor with the exact server or recorded refusal")
    return state


def exercise(binary, endpoint, api, space, page, page_changes, relay):
    run = binary.parent.parent
    url = smoke.identity.local_url("http://" + endpoint)
    page_id = canonical_uuid(page["id"])
    email, password = "writer@example.test", uuid.uuid4().hex
    writer = api("auth/register", display_name="Борис", email=email, password=password)["user"]
    user = canonical_uuid(writer["id"])
    members = f"spaces/{space['id']}/members"
    for path in (f"workspaces/{space['workspace_id']}/members", members):
        if api(path, email=email, role="member") != dict(user=writer, role="member"):
            raise RuntimeError("Expected the synthetic writer to join as a member")

    def change_role(role):
        changed = api(f"{members}/{user}", method="PATCH", role=role)
        if changed != dict(user=writer, role=role) or changed not in api(members):
            raise RuntimeError("Server did not confirm the writer's new space role")

    def snapshot():
        current = api(f"pages/{page_id}")
        ack.check_bytes(current["update"])
        if type(current["page"]["revision"]) is not int:
            raise RuntimeError("Expected an integer page revision")
        return current

    initial = snapshot()
    if (initial["page"] != page or page["revision"] != 0 or page.get("archived", False) is not False
            or page["space_id"] != space["id"] or page_changes() != []):
        raise RuntimeError("Expected a fresh writable page and empty server log")

    def observe(ui, phase, **events):
        # Called only outside duo.window, after quit/wait and before profile reuse.
        if ui.proc.returncode != 0:
            raise RuntimeError("Expected an exited profile writer")
        switch.check_saved(ui.profile, url)
        disk = recovery.disk_evidence(ui.profile, endpoint, user, page_id, writer_closed=True,
                                      wal_copy=run / f"disk-evidence-{ui.profile.name}-{phase}")
        current, rows = snapshot(), page_changes()
        proof = dict(pid=ui.proc.pid, exit=ui.proc.returncode, initial=initial, snapshot=current,
                     rows=rows, disk=disk, **events)
        (run / f"{phase}.json").write_text(json.dumps(proof, ensure_ascii=False, indent=2) + "\n")
        if current != initial or rows != []:
            raise RuntimeError("Unexpected server mutation or page_changes entry")
        return disk

    args = binary, endpoint, run / "screens", "writer", email, password
    with duo.window(*args) as first:
        profile = first.profile
        switch.check_start(first, url)
        relay.expected.put((initial, "queued"))
        first.login()
        switch.opened_note(first)
        first.at_end()
        first.command(f'type "{TEXT}"')
        original = relay.wait("withheld")
        pending = ack.pending_view(first, restarted=False, text=TEXT)
        first.capture("01-queued")
        relay.check_open()
    relay.wait("closed")
    queued = observe(first, "queued", withheld=original, pending=pending)
    check_queued(queued, original, initial)

    with duo.window(*args, profile=profile) as second:
        switch.check_start(second, url)
        relay.expected.put((initial, original))
        second.login()
        replay = relay.wait("replay")
        restored = ack.pending_view(second, restarted=True, text=TEXT)
        change_role("viewer")
        relay.check_open()
        relay.release.set_result(None)
        refusal = relay.wait("forwarded")
        held = held_view(second, reopened=False)
        relay.wait("closed")
        second.capture("02-refused")
    refused = observe(second, "refused", replay=replay, restored=restored, role="viewer", refusal=refusal, held=held)
    check_refused(queued, refused)

    # A viewer would suppress replay even if the recorded refusal had been lost.
    change_role("member")
    with duo.window(*args, profile=profile) as third:
        switch.check_start(third, url)
        relay.expected.put((initial, "reopened"))
        third.login()
        relay.wait("snapshot")
        reopened = held_view(third, reopened=True)
        relay.wait("closed")  # Require client EOF without a Push before requesting quit.
        third.capture("03-reopened")
    final = observe(third, "reopened", role="member", held=reopened)
    recovery.assert_retained(refused, final)


def main():
    with duo.pinned_client() as binary, smoke.isolated_server(with_changes=True) as (address, page_changes):
        api, space, page = smoke.seed_page(address)
        relay = RefusalRelay()
        with recovery.proxy.dropping_proxy(address, relay=relay) as (endpoint, _):
            try:
                exercise(binary, endpoint, api, space, page, page_changes, relay)
            finally:
                relay.release.cancel()
        if not relay.events.empty() or not relay.expected.empty():  # All proxy workers joined.
            raise RuntimeError("Unexpected sync activity or missing subscription")
    print(f"Native held FIFO restart passed; artifacts: {binary.parent.parent}")


if __name__ == "__main__":
    main()
