#!/usr/bin/env python3
"""B7.3f: duplicate and move whole blocks in two authorized, pinned Kit clients."""
import json
import os
import sys
from importlib import import_module

sys.dont_write_bytecode = True
bold = import_module("native-bold")
kinds, duo, smoke, recovery = bold.kinds, bold.duo, bold.smoke, bold.recovery


def drag_before(ui, source, target):
    handle = f"id:block-handle-{source}"
    ui.element(handle)
    box = ui.element(f"id:block-handle-{target}")["bounds"]
    if box["width"] <= 0 or box["height"] <= 0:
        raise RuntimeError("Empty block handle")
    # The center of a one-line row can already mean *after* it.
    x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 4
    ui.command(f"drag {handle} to {x} {y} steps=8")


def observe(ui, rows, group=(), *, empty_history=False):
    state = kinds.observe(ui, rows, empty_history=empty_history)
    if state.get("group") != [r["id"] for r in group]:
        raise RuntimeError("Unexpected whole-block selection")
    if group and ui.element(smoke.NOTE_INPUT)["focused"] is not True:
        raise RuntimeError("Block selection lost editor focus")
    return state


def verify_persistence(proof, phase, snapshot, journal, issues, disks):
    # Local snapshots can include retained tombstones. Each writer's last
    # local change must survive the restart independently of the server bytes.
    if (snapshot != proof["snapshot"] or journal != proof["journal"] or issues != proof["issues"]
            or disks != proof["after-ack-disk"]):
        raise RuntimeError(f"Unexpected change to the page, journal, task or local data during {phase}")


def exercise(owner, peer, api, page, task, users, proof):
    original = smoke.paragraph("")
    rows = [original]
    for ui in (owner, peer):
        duo.assert_caret(observe(ui, rows, empty_history=True), 0)
    authors = []
    peer_edited = False

    def row_start(row):
        return sum(kinds.units(r["text"]) + 1 for r in rows[:rows.index(row)])

    def synced(action, count=1, *, group=(), caret=None, redo=False, capture=False):
        nonlocal peer_edited
        author = "peer" if action == "peer" else "owner"
        peer_edited |= author == "peer"
        authors.extend([users[author]] * count)
        a, b = observe(owner, rows, group), observe(peer, rows)
        duo.assert_caret(a, kinds.document_end(rows) if caret is None else caret)
        peer_caret = kinds.document_end(rows[:rows.index(copies[1]) + 1]) if peer_edited else row_start(original)
        duo.assert_caret(b, peer_caret)
        if (not a["can_undo"] or a["can_redo"] != redo
                or b["can_undo"] != peer_edited or b["can_redo"]):
            raise RuntimeError(f"Wrong personal history after {action}")
        saved = api(f"pages/{page['id']}")
        if (type(saved["page"]["revision"]) is not int or saved["page"] != dict(page, revision=len(authors))
                or not recovery.valid_bytes(saved["update"], recovery.MAX_SNAPSHOT_BYTES)):
            raise RuntimeError(f"Expected revision {len(authors)} after {action}")
        proof["steps"].append(dict(action=action, revision=len(authors), owner=a, peer=b))
        if capture:
            for ui in (owner, peer):
                ui.capture(action)
        return saved

    def write(text):
        owner.command("type " + json.dumps(text, ensure_ascii=False))
        rows[-1]["text"] += text
        synced("type", len(text))

    owner.at_start()
    owner.click("block-kind")
    owner.click("block-kind-heading")
    rows[0]["kind"] = "heading"
    synced("heading")
    write("План🙂")
    owner.command("key enter")
    split = owner.note_blocks([rows[0]["text"], ""])
    rows.append(dict(smoke.paragraph(""), id=split["blocks"][1]["id"]))
    synced("split")
    write("Шаг ")
    owner.click("link-issue")
    owner.click("link-choice-0")
    rows[1].update(text="Шаг \ufffc", tasks=[[4, task]])
    synced("link")
    owner.command("key cmd-a left" + " shift-right" * len(rows[0]["text"]) + " cmd-b left")
    heading_end = kinds.units(rows[0]["text"])
    rows[0]["bold"] = [dict(start=0, end=heading_end)]
    synced("bold", caret=0)

    owner.command("key cmd-shift-l")
    synced("select", 0, group=rows[:1], caret=0)
    owner.command("key shift-down")
    synced("extend", 0, group=rows, caret=heading_end + 1, capture=True)
    # Duplicate is a structural operation. No pasteboard commands are issued.
    owner.command("key cmd-d")
    duplicated = owner.note_blocks([r["text"] for r in rows] * 2)["blocks"]
    copies = [dict(row, id=copy["id"]) for row, copy in zip(rows, duplicated[2:])]
    if len({r["id"] for r in rows + copies}) != 4:
        raise RuntimeError("Duplicate reused a source ID")
    rows.extend(copies)
    synced("duplicate", capture=True)

    # An untouched surface shows zero without a model selection. Bind the
    # peer's caret to the original heading before moving the copies past it.
    peer.at_start()
    owner.command("key cmd-shift-l shift-up")
    synced("reverse", 0, group=copies, caret=row_start(copies[0]))
    owner.command("key alt-up")
    rows.append(rows.pop(1))
    synced("move-up", group=copies, caret=row_start(copies[0]), capture=True)
    drag_before(owner, 2, 0)
    rows.insert(2, rows.pop(0))
    synced("drag", group=copies, caret=0, capture=True)

    peer.command("key left")
    duo.assert_caret(observe(peer, rows), kinds.document_end(copies))
    peer.command('type "!"')
    copies[1]["text"] += "!"
    synced("peer", group=copies, caret=0, capture=True)
    owner.command("key cmd-z")
    rows.insert(0, rows.pop(2))
    synced("undo-drag", caret=row_start(copies[0]), redo=True)
    owner.command("key cmd-z")
    rows.insert(1, rows.pop())
    synced("undo-key", caret=row_start(copies[0]), redo=True, capture=True)
    owner.command("key cmd-shift-z")
    rows.append(rows.pop(1))
    synced("redo-key", caret=row_start(copies[0]), redo=True)
    owner.command("key cmd-shift-z")
    rows.insert(2, rows.pop(0))
    saved = synced("redo-drag", caret=0, capture=True)
    return rows, saved, authors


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
        issue = api(path, title="Подготовить макет", status="todo")
        task = issue["id"]
        issues = api(path)
        if issues != [issue]:
            raise RuntimeError("Expected only the seeded task")
        proof = dict(page=page["id"], task=task, issues=issues, steps=[])
        profiles = {}
        for phase in ("after-ack", "reopened"):
            with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD,
                            profile=profiles.get("owner")) as a, \
                 duo.window(binary, address, screens, "peer", email, password, profile=profiles.get("peer")) as b:
                a.login()
                b.login()
                if phase == "after-ack":
                    rows, saved, authors = exercise(a, b, api, page, task, users, proof)
                    profiles = {ui.name: ui.profile for ui in (a, b)}
                    proof["snapshot"] = saved
                    proof["journal"] = changes()
                    bold.check_journal(proof["journal"], page["id"], authors)
                else:
                    proof["reopened"] = {}
                    for ui in (a, b):
                        state = observe(ui, rows, empty_history=True)
                        duo.assert_caret(state, 0)
                        proof["reopened"][ui.name] = state
                        ui.capture("reopened")
            disks = {ui.name: kinds.closed_disk(ui, address, users[ui.name], page["id"], phase) for ui in (a, b)}
            proof[phase + "-disk"] = disks
            verify_persistence(proof, phase, api(f"pages/{page['id']}"), changes(), api(path), disks)
            (run / f"block-groups-{phase}.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native block groups passed. Artifacts in {run}")


if __name__ == "__main__":
    main()
