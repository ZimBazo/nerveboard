#!/usr/bin/env python3
"""B7.2f: bold selections in two pinned Kit windows on an authorized local test server."""
import json
import os
import sys
from importlib import import_module

sys.dont_write_bytecode = True
kinds = import_module("native-block-kinds")
duo, smoke, recovery = kinds.duo, kinds.smoke, kinds.recovery
BUTTON = 'id:block-bold label:"Жирное начертание"'


def check_selection(ui, state, selection, active):
    if state["selection"] != selection or ui.element(smoke.NOTE_INPUT)["focused"] is not True:
        raise RuntimeError("Formatting moved the selection, reversed its direction or lost editor focus")
    if ui.element(BUTTON).get("checked") is not active:
        raise RuntimeError("Unexpected bold button state")


def check_journal(log, page_id, authors):
    seen = set()
    if len(log) != len(authors):
        raise RuntimeError("Unexpected number of server changes")
    for index, (page, author, revision, change, packet) in enumerate(log, 1):
        if (page != page_id or author != authors[index - 1] or type(revision) is not int or revision != index
                or smoke.canonical_uuid(change) in seen or not bytes.fromhex(packet)):
            raise RuntimeError("Wrong page, author, revision, duplicate change ID or empty update")
        seen.add(change)


def exercise(owner, peer, api, page, task, users, proof):
    rows = [smoke.paragraph("")]
    for ui in (owner, peer):
        duo.assert_caret(kinds.observe(ui, rows, empty_history=True), 0)

    authors = []
    snapshots = {}

    def synced(action, count=1, *, selection=None, active=None):
        author = "peer" if action == "peer" else "owner"
        authors.extend([users[author]] * count)
        a, b = kinds.observe(owner, rows), kinds.observe(peer, rows)
        if selection is None:
            duo.assert_caret(a, kinds.document_end(rows))
        else:
            check_selection(owner, a, selection, active)
            for ui in (owner, peer):
                ui.capture(action)
        peer_edited = author == "peer" or "peer" in snapshots
        duo.assert_caret(b, 5 if peer_edited else 0)
        if (not a["can_undo"] or a["can_redo"] != (action == "undo")
                or b["can_undo"] != peer_edited or b["can_redo"]):
            raise RuntimeError(f"Wrong personal history after {action}")
        saved = api(f"pages/{page['id']}")
        if (saved["page"] != dict(page, revision=len(authors))
                or not recovery.valid_bytes(saved["update"], recovery.MAX_SNAPSHOT_BYTES)):
            raise RuntimeError(f"Expected revision {len(authors)} after {action}")
        snapshots[author] = saved
        proof["steps"].append(dict(action=action, revision=len(authors), owner=a, peer=b))

    def write(text):
        owner.command("type " + json.dumps(text, ensure_ascii=False))
        rows[-1]["text"] += text
        synced("type", len(text))  # Kit delivers one text callback per scalar.

    owner.at_start()
    write("Итог встречи🙂")
    for _ in range(2):
        owner.command("key enter")
        state = owner.note_blocks([r["text"] for r in rows] + [""])
        rows.append(dict(smoke.paragraph(""), id=state["blocks"][-1]["id"]))
        synced("split")
    write("План ")
    owner.click("link-issue")
    owner.click("link-choice-0")
    rows[-1].update(text="План \ufffc", tasks=[[5, task]])
    synced("link")
    write(".")

    # Format only the word. The next selection also includes the emoji, an
    # empty paragraph and the task, but excludes the prefix and final period.
    owner.command("key cmd-a left" + " right" * 5 + " shift-right" * len("встречи"))
    word = dict(start=5, end=12, reversed=False)
    check_selection(owner, kinds.observe(owner, rows), word, False)
    owner.command("key cmd-b")
    rows[0]["bold"] = [dict(start=5, end=12)]
    synced("word", selection=word, active=True)

    owner.command("key cmd-a right left" + " shift-left" * len("встречи🙂\n\nПлан \ufffc"))
    mixed = dict(start=5, end=22, reversed=True)
    check_selection(owner, kinds.observe(owner, rows), mixed, False)
    owner.click_selector(BUTTON)
    rows[0]["bold"] = [dict(start=5, end=14)]
    rows[-1]["bold"] = [dict(start=0, end=6)]
    synced("mixed", selection=mixed, active=True)

    peer.at_start()
    peer.command("key right right right right")
    duo.assert_caret(kinds.observe(peer, rows), 4)
    peer.command('type "и"')
    rows[0].update(text="Итоги встречи🙂", bold=[dict(start=6, end=15)])
    shifted = dict(start=6, end=23, reversed=True)
    synced("peer", selection=shifted, active=True)

    owner.command("key cmd-z")
    rows[0]["bold"] = [dict(start=6, end=13)]
    rows[-1]["bold"] = []
    synced("undo", selection=shifted, active=False)
    owner.command("key cmd-shift-z")
    rows[0]["bold"] = [dict(start=6, end=15)]
    rows[-1]["bold"] = [dict(start=0, end=6)]
    synced("redo", selection=shifted, active=True)
    owner.command("key cmd-b")
    rows[0]["bold"] = []
    rows[-1]["bold"] = []
    synced("clear", selection=shifted, active=False)
    owner.click_selector(BUTTON)
    rows[0]["bold"] = [dict(start=6, end=15)]
    rows[-1]["bold"] = [dict(start=0, end=6)]
    synced("restore", selection=shifted, active=True)
    return rows, snapshots, authors


def main():
    if not os.environ.get("TEST_DATABASE_URL"):
        raise RuntimeError("Set TEST_DATABASE_URL for an owned, isolated PostgreSQL test instance")
    with duo.pinned_client() as binary, smoke.isolated_server(with_changes=True) as (address, changes):
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        member, email, password = recovery.invite_peer(api, space)
        users = dict(owner=api("me")["id"], peer=member["id"])
        path = f"spaces/{space['id']}/issues"
        api(path, title="Подготовить макет", status="todo")
        issues = api(path)
        task = issues[0]["id"]
        proof = dict(page=page["id"], task=task, steps=[])
        profiles = {}
        for phase in ("after-ack", "reopened"):
            with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD,
                            profile=profiles.get("owner")) as a, \
                 duo.window(binary, address, screens, "peer", email, password, profile=profiles.get("peer")) as b:
                a.login()
                b.login()
                if phase == "after-ack":
                    rows, snapshots, authors = exercise(a, b, api, page, task, users, proof)
                    profiles = {ui.name: ui.profile for ui in (a, b)}
                    proof["snapshots"] = snapshots
                    proof["journal"] = changes()
                    check_journal(proof["journal"], page["id"], authors)
                else:
                    proof["reopened"] = {}
                    for ui in (a, b):
                        state = kinds.observe(ui, rows, empty_history=True)
                        duo.assert_caret(state, 0)
                        proof["reopened"][ui.name] = state
                        ui.capture("reopened")
            disks = {}
            for ui in (a, b):
                disk = kinds.closed_disk(ui, address, users[ui.name], page["id"], phase)
                # Receiving a peer's update does not write a new local snapshot.
                if disk["snapshot"] != snapshots[ui.name]["update"]:
                    raise RuntimeError(f"Wrong last local snapshot for {ui.name}")
                disks[ui.name] = disk
            proof[phase + "-disk"] = disks
            if (api(f"pages/{page['id']}") != snapshots["owner"] or changes() != proof["journal"]
                    or api(path) != issues or disks != proof["after-ack-disk"]):
                raise RuntimeError(f"Unexpected change to the page, journal, task or local data during {phase}")
            (run / f"bold-{phase}.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native bold passed. Artifacts in {run}")


if __name__ == "__main__":
    main()
