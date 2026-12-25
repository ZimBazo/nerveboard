#!/usr/bin/env python3
"""Native B6.5d scenarios for choosing what to do with a refused FIFO.

This is an opt-in runtime script.  It deliberately starts with the B6.4h
refusal (the server changes the writer to ``viewer`` and sends the real
``forbidden`` response), then exercises both editor choices:

* cancel the discard warning and retry the original three packets, and
* confirm discard, reopen without a Push, and make one fresh edit.

The relay is only a transparent observer/gate. It never fabricates a server
answer or writes SQLite. The autonomous tests cover the evidence predicates.
"""
import json
import sys
import uuid
from concurrent.futures import Future
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid

refusal = import_module("native-recovery-refusal")
ack = refusal.ack
recovery, switch = refusal.recovery, refusal.switch
duo, smoke = refusal.duo, refusal.smoke

TEXT = "Да!"
FRESH_TEXT = ack.TEXT  # A single native scalar produces exactly one fresh Push.
RETRY_LABEL = "Повторить отправку"
DISCARD_LABEL = "Отказаться от правок…"
WARNING_LABEL = "Удалить всю очередь (3) с этого устройства? Эти правки не будут отправлены. Отменить удаление нельзя. Останутся версия сервера и временный черновик."
STATUS_LABEL = "Сервер отклонил правку. В очереди: 3. Повтор начнётся с первой правки и остановится при новом отказе."


class ResolutionRelay(refusal.RefusalRelay):
    """B6.4h refusal plus explicit post-review wire phases."""

    def __init__(self):
        super().__init__()
        self.originals = []

    def refusal_head(self):
        if len(self.originals) != 3:
            raise RuntimeError("Refusal phase requires the original three packets")
        change = self.originals[0]
        return dict(type="push", change_id=change["id"], update=change["update"])

    def exchange(self, client, peer, server, phase):
        if phase == "queued":
            return super().exchange(client, peer, server, phase)
        if phase == "refused":
            # The phase name is a control value, not packet evidence. Compare
            # the restart Push with the saved original head byte-for-byte.
            wire, push = ack.read_push(client, self.refusal_head())
            self.events.put(("replay", push))
            self.release.result(timeout=10)
            peer.sendall(wire)
            reply_wire, reply = ack.read_frame(server, masked=False)
            if reply != dict(type="error", error=dict(code="forbidden", message=refusal.DENIED)):
                raise RuntimeError("Expected the server's read-only Push refusal")
            client.wfile.write(reply_wire)
            self.events.put(("forwarded", reply))
            return
        if phase == "review":
            # Like B6.4h, drain to EOF and fail on any frame after Snapshot.
            self.events.put(("review", None))
            return
        if phase == "retry":
            if len(self.originals) != 3:
                raise RuntimeError("Retry phase requires the original three packets")
            for revision, original in enumerate(self.originals, 1):
                expected = dict(type="push", change_id=original["id"], update=original["update"])
                wire, push = ack.read_push(client, expected)
                peer.sendall(wire)
                reply_wire, reply = ack.read_frame(server, masked=False)
                if reply != dict(push, type="applied", revision=revision):
                    raise RuntimeError("Expected the real ACK for the original FIFO packet")
                client.wfile.write(reply_wire)
                self.events.put(("ack", dict(push=push, applied=reply)))
            return
        if phase == "discard":
            self.events.put(("discard-snapshot", None))
            return
        if phase == "fresh":
            self.events.put(("fresh-snapshot", None))
            wire, push = ack.read_push(client)
            if any(push["change_id"] == item["id"] for item in self.originals):
                raise RuntimeError("Discarded FIFO packet was sent after the fresh subscription")
            peer.sendall(wire)
            reply_wire, reply = ack.read_frame(server, masked=False)
            if reply != dict(push, type="applied", revision=1):
                raise RuntimeError("Expected the real ACK for the first fresh edit")
            client.wfile.write(reply_wire)
            self.events.put(("fresh-ack", dict(push=push, applied=reply)))
            return
        raise RuntimeError(f"Unexpected resolution relay phase: {phase}")


def ready_label(ui, selector, label):
    ui.ready(f"{selector} label:{json.dumps(label, ensure_ascii=False)}")


def review_view(ui, changes):
    """Check the exact review projection without touching the system clipboard."""
    ready_label(ui, "id:rejection-status", STATUS_LABEL)
    ready_label(ui, "role:button id:rejection-retry", RETRY_LABEL)
    ready_label(ui, "role:button id:rejection-discard", DISCARD_LABEL)
    ready_label(ui, "id:rejection-draft", TEXT)
    for index, change in enumerate(changes):
        label = f"{index + 1}. {'отклонена' if change['rejected'] else 'зависимая'} · {len(change['update'])} Б · {change['id']}"
        ready_label(ui, f"id:rejection-change-{index}", label)


def assert_review_controls(elements, changes, draft=TEXT):
    """Autonomous counterpart of ``review_view`` for driver regressions."""
    if elements.get("status") != STATUS_LABEL or elements.get("draft") != draft:
        raise RuntimeError("Review did not show the server refusal and complete draft")
    if elements.get("retry") != RETRY_LABEL or elements.get("discard") != DISCARD_LABEL:
        raise RuntimeError("Review did not expose the exact choice buttons")
    expected = [
        f"{i + 1}. {'отклонена' if c['rejected'] else 'зависимая'} · {len(c['update'])} Б · {c['id']}"
        for i, c in enumerate(changes)
    ]
    if elements.get("changes") != expected:
        raise RuntimeError("Review changed FIFO order, status, ID, or byte size")


def assert_no_push(events):
    if events:
        raise RuntimeError(f"A sync event occurred before the explicit choice: {events!r}")


def assert_replay_evidence(before, after, rows, page_id, user, expected_snapshot):
    """Require all original packets to be ACKed in FIFO order, with no loss."""
    original = before["changes"]
    if len(original) != 3 or any(c["rejected"] for c in original):
        raise RuntimeError("Retry evidence lost the original three queued packets")
    if after["changes"] or after["draft"] != TEXT or after["snapshot"] != expected_snapshot:
        raise RuntimeError("Retry did not leave the exact acknowledged snapshot and draft")
    expected_rows = [[page_id, user, i + 1, c["id"], bytes(c["update"]).hex()]
                     for i, c in enumerate(original)]
    if rows != expected_rows:
        raise RuntimeError("Server journal is not the exact FIFO of original IDs and bytes")


def assert_discard_evidence(before, after, rows, page_id, user):
    """Discard is local-only until a new edit; its export survives that reopen."""
    if (before["draft"] != TEXT or not before["changes"]
            or after["page"] != page_id or after["user"] != user):
        raise RuntimeError("Discard evidence did not start from the retained refusal")
    # The reopened editor takes the fresh server snapshot. SQLite keeps the
    # old local snapshot and export under a new version until the next edit.
    if (after["changes"] or after["draft"] != TEXT or after["snapshot"] != before["snapshot"]
            or after["version"] == before["version"]):
        raise RuntimeError("Discard did not retire the FIFO and preserve the local export under a new version")
    if rows:
        raise RuntimeError("Discard changed the server journal")


def assert_fresh_evidence(after, rows, page_id, user, old_ids):
    if after["changes"] or after["draft"] is not None:
        raise RuntimeError("The first fresh edit did not replace the discarded export")
    if len(rows) != 1 or rows[0][0:2] != [page_id, user] or rows[0][2] != 1:
        raise RuntimeError("Fresh edit did not create exactly one server journal row")
    if rows[0][3] in old_ids:
        raise RuntimeError("Fresh edit reused a discarded change ID")


def _snapshot(api, page_id):
    current = api(f"pages/{page_id}")
    ack.check_bytes(current["update"])
    if type(current["page"]["revision"]) is not int:
        raise RuntimeError("Expected an integer page revision")
    return current


def exercise_branch(binary, endpoint, api, space, page, page_changes, relay, branch):
    run = binary.parent.parent
    url = smoke.identity.local_url("http://" + endpoint)
    page_id = canonical_uuid(page["id"])
    email, password = f"writer-{branch}@example.test", uuid.uuid4().hex
    writer = api("auth/register", display_name="Борис", email=email, password=password)["user"]
    user = canonical_uuid(writer["id"])
    members = f"spaces/{space['id']}/members"
    for path in (f"workspaces/{space['workspace_id']}/members", members):
        if api(path, email=email, role="member") != dict(user=writer, role="member"):
            raise RuntimeError("Expected the synthetic writer to join as a member")

    def role(value):
        changed = api(f"{members}/{user}", method="PATCH", role=value)
        if changed != dict(user=writer, role=value) or changed not in api(members):
            raise RuntimeError("Server did not confirm the synthetic role change")

    initial = _snapshot(api, page_id)
    initial_rows = page_changes()

    def changes():
        rows = page_changes()
        if [row for row in rows if row[0] != page_id] != initial_rows:
            raise RuntimeError("Server journal changed outside the current branch")
        return [row for row in rows if row[0] == page_id]

    def unchanged():
        if _snapshot(api, page_id) != initial or changes():
            raise RuntimeError("Unexpected server mutation before explicit resolution")

    if (initial["page"] != page or page["revision"] != 0 or page.get("archived", False) is not False
            or page["space_id"] != space["id"] or changes() or (branch == "retry" and initial_rows)):
        raise RuntimeError("Expected an independent fresh page and empty server journal")
    args = binary, endpoint, run / "screens", f"writer-{branch}", email, password
    # RefusalRelay uses a one-shot gate for the real role change.  A branch is
    # independent even when both are run under one isolated server/proxy.
    relay.release = Future()

    with duo.window(*args) as first:
        profile = first.profile
        switch.check_start(first, url)
        relay.expected.put((initial, "queued"))
        first.login()
        switch.opened_note(first)
        first.at_end()
        first.command(f'type "{TEXT}"')
        original = relay.wait("withheld")
        relay.originals = []
        pending = ack.pending_view(first, restarted=False, text=TEXT)
        first.capture("01-queued-" + branch)
        relay.check_open()
    relay.wait("closed")
    queued = recovery.disk_evidence(profile, endpoint, user, page_id, writer_closed=True,
                                     wal_copy=run / f"disk-evidence-{profile.name}-queued")
    refusal.check_queued(queued, original, initial)
    unchanged()
    relay.originals = queued["changes"]

    with duo.window(*args, profile=profile) as second:
        switch.check_start(second, url)
        relay.expected.put((initial, "refused"))
        second.login()
        replay = relay.wait("replay")
        restored = ack.pending_view(second, restarted=True, text=TEXT)
        role("viewer")
        relay.check_open()
        relay.release.set_result(None)
        refusal_wire = relay.wait("forwarded")
        held = refusal.held_view(second, reopened=False)
        relay.wait("closed")
        second.capture("02-refused-" + branch)
    refused = recovery.disk_evidence(profile, endpoint, user, page_id, writer_closed=True,
                                      wal_copy=run / f"disk-evidence-{profile.name}-refused")
    refusal.check_refused(queued, refused)
    unchanged()

    role("member")
    relay.expected.put((initial, "review"))
    with duo.window(*args, profile=profile) as third:
        switch.check_start(third, url)
        third.login()
        relay.wait("review")
        held_again = refusal.held_view(third, reopened=True)
        relay.wait("closed")
        review_view(third, refused["changes"])
        third.capture("03-review-" + branch)
        relay.check_open()

        third.click("rejection-discard")
        ready_label(third, "id:rejection-warning", WARNING_LABEL)
        third.ready('role:button id:rejection-cancel label:"Отмена"')
        third.ready('role:button id:rejection-confirm label:"Удалить всю очередь"')
        third.click("rejection-cancel")
        review_view(third, refused["changes"])
        relay.check_open()
        unchanged()

        if branch == "retry":
            relay.expected.put((initial, "retry"))
            third.click("rejection-retry")
            for _ in relay.originals:
                relay.wait("ack")
            synced = third.note_blocks([TEXT], ids=["p"])
            if synced["pending"] != 0 or synced["error"] is not None:
                raise RuntimeError("Retry did not return the editor to an acknowledged state")
            third.capture("04-retried-" + branch)
        else:
            relay.expected.put((initial, "discard"))
            third.click("rejection-discard")
            ready_label(third, "id:rejection-warning", WARNING_LABEL)
            third.click("rejection-confirm")
            relay.wait("discard-snapshot")
            state = third.note_blocks([""], ids=["p"])
            if state["pending"] != 0:
                raise RuntimeError("Discard reopened with a non-empty FIFO")
            third.ready('role:button id:local-draft label:"Скопировать черновик LiveNote"')
            third.capture("04-discarded-" + branch)

    relay.wait("closed")
    discarded = None
    if branch == "discard":
        discarded = recovery.disk_evidence(
            profile, endpoint, user, page_id, writer_closed=True,
            wal_copy=run / f"disk-evidence-{profile.name}-discarded")
        discard_snapshot, rows = _snapshot(api, page_id), changes()
        assert_discard_evidence(refused, discarded, rows, page_id, user)
        if discard_snapshot != initial or discard_snapshot["page"]["revision"] != 0:
            raise RuntimeError("Discard changed the server before the fresh edit")
        relay.expected.put((initial, "fresh"))
        with duo.window(*args, profile=profile) as fourth:
            switch.check_start(fourth, url)
            fourth.login()
            relay.wait("fresh-snapshot")
            fourth.note_blocks([""], ids=["p"])
            fourth.at_end()
            fourth.insert(FRESH_TEXT)
            fourth.reply()
            fresh = relay.wait("fresh-ack")["push"]
            fourth.note_blocks([FRESH_TEXT], ids=["p"])
            fourth.capture("05-fresh-" + branch)
        relay.wait("closed")

    final = recovery.disk_evidence(profile, endpoint, user, page_id, writer_closed=True,
                                   wal_copy=run / f"disk-evidence-{profile.name}-final")
    current, rows = _snapshot(api, page_id), changes()
    if branch == "retry":
        if current["page"]["revision"] != 3:
            raise RuntimeError("Retry did not produce exactly three server revisions")
        assert_replay_evidence(queued, final, rows, page_id, user, current["update"])
    else:
        if discarded is None:
            raise RuntimeError("Discard branch did not produce a stopped-writer evidence phase")
        # A second readonly observation is intentionally after the writer has
        # stopped; it is the disk proof that the new edit replaced the export.
        if current["page"]["revision"] != 1:
            raise RuntimeError("Fresh edit did not produce server revision 1")
        assert_fresh_evidence(final, rows, page_id, user,
                              {change["id"] for change in refused["changes"]})
        if (final["snapshot"] != current["update"] or final["version"] == discarded["version"]
                or rows[0][3:] != [fresh["change_id"], bytes(fresh["update"]).hex()]):
            raise RuntimeError("Fresh edit did not match the acknowledged SQLite and journal bytes")
    return dict(branch=branch, initial=initial, queued=queued, refused=refused,
                discarded=discarded, final=final, snapshot=current, rows=rows, pending=pending,
                replay=replay, refusal=refusal_wire, held=held, reopened=held_again)


def main():
    with duo.pinned_client() as binary, smoke.isolated_server(with_changes=True) as (address, page_changes):
        api, space, retry_page = smoke.seed_page(address)
        relay = ResolutionRelay()
        with recovery.proxy.dropping_proxy(address, relay=relay) as (endpoint, _):
            try:
                retry = exercise_branch(binary, endpoint, api, space, retry_page, page_changes, relay, "retry")
                api, space, discard_page = smoke.seed_page(address, email="alina-discard@example.test")
                discard = exercise_branch(binary, endpoint, api, space, discard_page, page_changes, relay, "discard")
                run = binary.parent.parent
                (run / "resolution.json").write_text(
                    json.dumps(dict(retry=retry, discard=discard), ensure_ascii=False, indent=2) + "\n"
                )
            finally:
                relay.release.cancel()
        if not relay.events.empty() or not relay.expected.empty():
            raise RuntimeError("Unexpected sync activity or missing resolution subscription")
    print(f"Native rejection resolution passed; artifacts: {binary.parent.parent}")


if __name__ == "__main__":
    main()
