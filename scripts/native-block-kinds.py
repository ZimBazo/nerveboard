#!/usr/bin/env python3
"""B7.1g: two pinned Kit clients on an authorized synthetic loopback server."""
import json
import sys
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import note

recovery = import_module("native-recovery")
duo, smoke = recovery.duo, recovery.smoke


def units(text):
    return len(text.encode("utf-16-le")) // 2


def document_end(rows):
    return units("\n".join(r["text"] for r in rows))


def observe(ui, rows, *, empty_history=False):
    state = note(ui, [r["text"] for r in rows], ids=[r["id"] for r in rows],
                 bold=[r["bold"] for r in rows],
                 styles=[(r["kind"], r["number"]) for r in rows],
                 tasks=[(r["id"], at, task) for r in rows for at, task in r["tasks"]])
    if empty_history and (state["can_undo"] or state["can_redo"]):
        raise RuntimeError("Opening the note populated personal history")
    return state


def check_wrap(ui, rows):
    # Home moves to the current visual line, not the start of the logical block.
    text = rows[-1]["text"]
    end = document_end(rows)
    duo.assert_caret(observe(ui, rows), end)
    ui.command("key home")
    state = observe(ui, rows)
    offset = state["selection"]["start"]
    duo.assert_caret(state, offset)
    if "\n" in text or "\r" in text or not end - units(text) < offset < end:
        raise RuntimeError("Expected a soft wrap inside item 10")
    ui.command("key cmd-a right")
    duo.assert_caret(observe(ui, rows), end)
    return offset


def markers(ui, rows, task):
    start = sum(units(row["text"]) + 1 for row in rows[:-1])
    label = "Выполнено" if rows[-1]["kind"] == "checked" else "Не выполнено"
    checkbox = f'id:block-checkbox-{start} label:"{label}"'
    link = f'role:button id:inline-task-{start} label:"Открыть задачу {task}"'
    box = ui.element(checkbox)["bounds"]
    button = ui.element(link)["bounds"]
    if box["x"] + box["width"] >= button["x"] or box["y"] != button["y"]:
        raise RuntimeError("Checkbox and task must be distinct adjacent targets on one line")
    return checkbox, link


def follow_inline(ui, selector, api, path, issues):
    # Save through the actual inline hit target to prove the editor's UUID, not just its title.
    first, target, last = issues
    ui.click_selector(selector)
    ui.ready("id:task-title within=task-editor", target["title"])
    ui.capture("08-inline-card")
    changed = dict(target, title="Согласовано", version=target["version"] + 1)
    ui.click("task-title")
    ui.command("key cmd-a")
    ui.command("type " + changed["title"])
    ui.ready("id:task-title", changed["title"])
    ui.click("task-save")
    ui.ready("id:tasks-refresh")
    if api(path) != [first, changed, last]:
        raise RuntimeError("Inline click did not update only the linked UUID")
    return changed


def exercise(owner, peer, api, page, path, issues, proof):
    rows = [smoke.paragraph("")]
    task = issues[1]["id"]
    revision = 0
    peer_caret = None

    def synced(action, count=1, capture=None):
        nonlocal revision
        revision += count
        a, b = observe(owner, rows), observe(peer, rows)
        duo.assert_caret(a, document_end(rows))
        if peer_caret is not None:
            duo.assert_caret(b, peer_caret)
        if (not a["can_undo"] or a["can_redo"] != (action == "undo")
                or b["can_undo"] != (peer_caret is not None) or b["can_redo"]):
            raise RuntimeError(f"Unexpected personal histories after {action}")
        saved = api(f"pages/{page['id']}")
        if (type(saved["page"]["revision"]) is not int or saved["page"] != dict(page, revision=revision)
                or not recovery.valid_bytes(saved["update"], recovery.MAX_SNAPSHOT_BYTES)):
            raise RuntimeError(f"Expected exactly {revision} acknowledged changes after {action}")
        proof["steps"].append(dict(action=action, revision=revision, owner=a, peer=b))
        if capture:
            for ui in (owner, peer):
                ui.capture(capture)
        return saved

    def choose(kind):
        owner.click("block-kind")
        owner.click("block-kind-" + kind)
        rows[-1].update(kind=kind, number=1 if kind == "numbered" else None)
        synced(kind)

    def write(text, capture=None):
        owner.command("type " + json.dumps(text, ensure_ascii=False))
        rows[-1]["text"] += text
        synced("type", len(text), capture)  # Kit sends one native callback per scalar.

    def split(kind="paragraph", number=None):
        owner.command("key enter")
        # Only the new right ID is unknown. Both clients must retain every prior ID.
        state = owner.note_blocks([r["text"] for r in rows] + [""])
        rows.append(dict(smoke.paragraph(""), id=state["blocks"][-1]["id"], kind=kind, number=number))
        synced("split")

    for ui in (owner, peer):
        duo.assert_caret(observe(ui, rows, empty_history=True), 0)
    owner.at_start()
    choose("heading")
    write("План🙂")
    split()
    choose("heading2")
    write("Этапы")
    split()
    choose("bulleted")
    write("Задачи", "01-headings-bullet")
    split("bulleted")
    owner.command("key backspace")
    rows[-1].update(kind="paragraph")
    synced("backspace")
    choose("numbered")
    for number, text in enumerate(("Цель", "Срок", "План", "Макет", "Цвет", "Текст", "Фото", "Тест", "Сдача"), 1):
        if number > 1:
            split("numbered", number)
        write(text)
    split("numbered", 10)
    # Bounded bursts: each scalar is a separate durable edit, but no sleep per character.
    write("Проверить перенос длинной строки отчёта: ")
    write("на следующей строке текст продолжается без нового номера ")
    write("и сохраняет отступ десятого пункта списка.")
    peer.at_end()
    proof["wrap_home"] = {}
    for ui in (owner, peer):
        proof["wrap_home"][ui.name] = check_wrap(ui, rows)
        ui.capture("02-wrap")
    if proof["wrap_home"][owner.name] != proof["wrap_home"][peer.name]:
        raise RuntimeError("Different wrap positions in equal-sized windows")
    split("numbered", 11)
    owner.command("key enter")
    rows[-1].update(kind="paragraph", number=None)
    synced("exit-list")
    choose("unchecked")
    owner.click("link-issue")
    owner.click("link-choice-1")
    rows[-1].update(text="\ufffc", tasks=[[0, task]])
    synced("link", capture="03-linked")
    checkbox, _ = markers(owner, rows, task)
    owner.click_selector(checkbox)
    rows[-1].update(kind="checked")
    synced("toggle", capture="04-checked")

    peer.at_start()
    peer.command("key right")
    duo.assert_caret(observe(peer, rows), 1)
    peer.command('type "!"')
    rows[0]["text"] = "П!лан🙂"
    peer_caret = 2
    synced("peer", capture="05-peer")
    owner.command("key cmd-z")
    rows[-1].update(kind="unchecked")
    synced("undo", capture="06-undo")
    markers(owner, rows, task)
    owner.command("key cmd-shift-z")
    rows[-1].update(kind="checked")
    saved = synced("redo", capture="07-redo")
    _, link = markers(owner, rows, task)
    proof["edited_issue"] = follow_inline(owner, link, api, path, issues)
    return rows, saved


def closed_disk(ui, address, user, page, phase):
    if ui.proc.poll() != 0:
        raise RuntimeError("Expected a reaped successful writer before inspecting SQLite")
    copy = ui.profile.parent / f"disk-evidence-{ui.profile.name}-{phase}"
    disk = recovery.disk_evidence(ui.profile, address, user, page, writer_closed=True, wal_copy=copy)
    if disk["changes"] or disk["recorded_held"] or disk["draft"] is not None:
        raise RuntimeError("Acknowledged note left a queue, rejection or draft on disk")
    return disk


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        owner_id = api("me")["id"]
        member, email, password = recovery.invite_peer(api, space)
        path = f"spaces/{space['id']}/issues"
        for title in ("Проверить текст", "Обсудить макет", "Сверить сроки"):
            api(path, title=title, status="todo")
        issues = api(path)
        proof = dict(page=page["id"], task=issues[1]["id"], steps=[])
        profiles = None, None
        for phase in ("after-ack", "reopened"):
            with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD, profile=profiles[0]) as a, \
                 duo.window(binary, address, screens, "peer", email, password, profile=profiles[1]) as b:
                a.login()
                b.login()
                if phase == "after-ack":
                    rows, saved = exercise(a, b, api, page, path, issues, proof)
                    profiles = a.profile, b.profile
                    proof["snapshot"] = saved
                else:
                    proof["reopened"] = {}
                    for ui in (a, b):
                        state = observe(ui, rows, empty_history=True)
                        duo.assert_caret(state, 0)
                        proof["reopened"][ui.name] = state
                        ui.capture("09-reopened-top")
                        ui.at_end()
                        duo.assert_caret(observe(ui, rows), document_end(rows))
                        markers(ui, rows, proof["task"])
                        ui.capture("10-reopened-end")
            proof[phase + "-disk"] = [closed_disk(ui, address, user, page["id"], phase)
                                      for ui, user in ((a, owner_id), (b, member["id"]))]
            if api(f"pages/{page['id']}") != saved:
                raise RuntimeError(f"Unexpected server write during {phase}")
            (run / f"block-kinds-{phase}.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native block kinds passed; artifacts: {run}")


if __name__ == "__main__":
    main()
