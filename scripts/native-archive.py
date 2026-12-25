#!/usr/bin/env python3
"""Exercise note and task archives and a previously authorized note link in GPUI.

Code/pure port only. Runtime needs separate GUI/DB authorization and the packaged
isolated test identity. All artifacts stay in a fresh target/native-runs/<UUID>/.
"""

import sys
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note, task_selector
links = import_module("native-issue-link")
duo, smoke = links.duo, links.smoke
RENAMED = "Решения встречи"


def archived_card(ui, issue):
    canonical_uuid(issue["id"])
    ui.ready('id:task-archived label:"В архиве"')
    ui.ready(f'id:task-view-title label:"{issue["title"]}" within=task-editor')
    for field in ("task-save", "task-archive", "task-title"):
        if ui.command(f"find id:{field}")["count"]:
            raise RuntimeError(f"{ui.name} can edit an archived task")


def exercise(owner, reader, api, space, page, reader_id):
    base = f"spaces/{space['id']}"
    issue = api(f"{base}/issues", title="Проверить архив", status="todo")
    canonical_uuid(page["id"])
    canonical_uuid(issue["id"])
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    if card["kind"]["issue_id"] != issue["id"] or api(f"{base}/board") != [card]:
        raise RuntimeError("Board must retain the exact canonical task UUID")
    markers = [("p", 0, issue["id"])]
    owner.login()
    note(owner, [""], ids=["p"])
    owner.at_start()
    owner.click("link-issue")
    owner.click("link-choice-0")
    note(owner, ["\ufffc"], ids=["p"], tasks=markers)
    reader.login()
    note(reader, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    saved = api(f"pages/{page['id']}")
    if saved["page"]["id"] != page["id"] or not saved["update"] or saved["page"]["revision"] != 1:
        raise RuntimeError("Native link did not persist exactly once in the canonical note")
    reader.click_selector(smoke.NOTE_INPUT)
    reader.command('type "!"')
    reader.command("key enter cmd-z")
    note(reader, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    if api(f"pages/{page['id']}") != saved:
        raise RuntimeError("Reader input wrote to the note")

    owner.click("note-rename")
    owner.ready("id:create-name", page["title"])
    owner.click("create-name")
    owner.command("key cmd-a")
    owner.command(f"type {RENAMED}")
    owner.ready("id:create-name", RENAMED)
    owner.click("create-submit")
    for ui in (owner, reader):
        ui.ready(f'id:note-title label:"{RENAMED}"')
        note(ui, ["\ufffc"], ids=["p"], tasks=markers, writable=ui is owner)
    renamed = dict(saved, page=dict(saved["page"], title=RENAMED))
    if api(f"pages/{page['id']}") != renamed:
        raise RuntimeError("Rename changed the note identity, revision or blocks")

    links.follow_link(owner, issue["id"], "01-active")
    owner.ready("id:task-title within=task-editor", issue["title"])
    owner.click("task-archive")
    owner.ready("id:tasks-refresh")
    archived = dict(issue, archived=True, version=issue["version"] + 1)
    if api(f"{base}/issues") or api(f"issues/{issue['id']}") != archived:
        raise RuntimeError("Archived issue remained active or changed other fields")
    owner.command('click role:button label:"Архив задач"')
    owner.ready(f'role:button id:{issue["id"]} label:"{issue["key"]} · {issue["title"]} · В архиве"')
    owner.capture("02-task-archive")
    owner.click("nav-board")
    owner.ready("id:board-surface")
    owner.ready("id:board-refresh")
    owner.command("frame 3")
    owner.capture("02-board-archive")
    links.click_card(owner)
    archived_card(owner, archived)
    owner.click("task-dismiss")
    owner.ready("id:tasks-refresh")

    owner.click("nav-notes")
    note(owner, ["\ufffc"], ids=["p"], tasks=markers)
    owner.click("note-archive")
    owner.ready('id:create-submit label:"В архив"')
    owner.click("create-submit")
    for ui in (owner, reader):
        ui.ready("id:note-archived")
        note(ui, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
        for control in ("note-rename", "note-archive"):
            if ui.command(f"find id:{control}")["count"]:
                raise RuntimeError(f"{ui.name} can modify an archived note")
        ui.click_selector(smoke.NOTE_INPUT)
        ui.command('type "!"')
        ui.command("key enter cmd-z")
        note(ui, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    owner.ready("id:archived-page-0")
    now = api(f"pages/{page['id']}")
    if api(f"{base}/pages") or now != dict(saved, page=dict(saved["page"], title=RENAMED, archived=True)):
        raise RuntimeError("Archiving the note changed its text or left it active")

    for ui in (owner, reader):
        links.follow_link(ui, issue["id"], "03-archived")
        archived_card(ui, archived)
        ui.capture("04-archived-card")

    reader.click("task-dismiss")
    reader.ready("id:tasks-refresh")
    reader.click("nav-notes")
    state = note(reader, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    # Capture the canonical cached button before revocation. The socket may
    # already report denial afterwards; the healthy task reader must still fail
    # closed on that state. Opening this existing button must recheck access.
    selector = task_selector(state, issue["id"])
    api(f"{base}/members/{reader_id}", method="DELETE")
    reader.capture("05-revoked-cached-link")
    reader.click_selector(selector)
    reader.ready("id:tasks-reload")
    if reader.command('find id:task-editor')["count"] or reader.command('find id:task-archived')["count"]:
        raise RuntimeError("The old link opened after team access was revoked")
    reader.capture("06-access-revoked")
    if (api(f"pages/{page['id']}") != now or api(f"issues/{issue['id']}") != archived
            or api(f"{base}/board") != [card]):
        raise RuntimeError("Archived/denied navigation changed the note, task or board UUID")
    print("Old link opened a read-only archived card for both roles and stopped opening after access was revoked")
    return archived, now, card


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        screens = binary.parent.parent / "screens"
        api, space, page = smoke.seed_page(address)
        email, password = "viewer@example.test", uuid.uuid4().hex
        reader = api("auth/register", display_name="Мария Соколова", email=email, password=password)["user"]
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="viewer")
        api(f"spaces/{space['id']}/members", email=email, role="viewer")
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
             duo.window(binary, address, screens, "reader", email, password) as viewer:
            archived, saved, card = exercise(owner, viewer, api, space, page, reader["id"])
            profile = owner.profile
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD,
                        profile=profile) as owner:
            owner.login()
            owner.click("archived-page-0")
            state = note(owner, ["\ufffc"], ids=["p"], tasks=[("p", 0, archived["id"])], writable=False)
            if state["can_undo"] or state["can_redo"]:
                raise RuntimeError("Restarted archived note retained history")
            owner.ready(f'id:note-title label:"{RENAMED}"')
            links.follow_link(owner, archived["id"], "07-restart")
            archived_card(owner, archived)
            owner.click("task-dismiss")
        if (api(f"pages/{page['id']}") != saved or api(f"issues/{archived['id']}") != archived
                or api(f"spaces/{space['id']}/board") != [card]):
            raise RuntimeError("Restart changed archived note/task/board identity")
    print(f"Native archive checks passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
