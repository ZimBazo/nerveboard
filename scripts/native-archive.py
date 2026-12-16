#!/usr/bin/env python3
"""Exercise note and task archives and a previously authorized note link in GPUI.

Use the native-tests build and local PostgreSQL described in native-smoke.py.
Run from the repository root.
"""

import sys
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
links = import_module("native-issue-link")
duo, smoke = links.duo, links.smoke
RENAMED = "Решения встречи"


def archived_card(ui, title):
    ui.ready('id:task-archived label:"В архиве"')
    ui.ready(f'id:task-view-title label:"{title}"')
    for field in ("task-save", "task-archive", "task-title"):
        if ui.command(f"find id:{field}")["count"]:
            raise RuntimeError(f"{ui.name} can edit an archived task")


def exercise(owner, reader, api, space, page, reader_id):
    base = f"spaces/{space['id']}"
    issue = api(f"{base}/issues", title="Проверить архив", status="todo")
    api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
        kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    token = f"[[issue:{issue['id']}]]"
    owner.login()
    owner.ready("id:undo")
    owner.click("link-issue")
    owner.click("link-choice-0")
    owner.ready(smoke.NOTE_INPUT, token)
    reader.login()
    reader.ready(smoke.NOTE_INPUT, token)
    saved = api(f"pages/{page['id']}")

    owner.click("note-rename")
    owner.ready("id:create-name", page["title"])
    owner.click("create-name")
    owner.command("key cmd-a")
    owner.command(f"type {RENAMED}")
    owner.ready("id:create-name", RENAMED)
    owner.click("create-submit")
    for ui in (owner, reader):
        ui.ready(f'id:note-title label:"{RENAMED}"')
        ui.ready(smoke.NOTE_INPUT, token)

    links.follow_link(owner, token, "01-active")
    owner.ready("id:task-title within=task-editor", issue["title"])
    owner.click("task-archive")
    owner.ready("id:tasks-refresh")
    if api(f"{base}/issues") or api(f"issues/{issue['id']}") != dict(
            issue, archived=True, version=issue["version"] + 1):
        raise RuntimeError("Archived issue remained active or changed other fields")
    owner.command('click role:button label:"Архив задач"')
    owner.ready(f'role:button label:"{issue["key"]} · {issue["title"]} · В архиве"')
    owner.capture("02-task-archive")
    owner.click("nav-board")
    owner.ready("id:board-surface")
    owner.ready("id:board-refresh")
    owner.command("frame 3")
    owner.capture("02-board-archive")
    links.click_card(owner)
    archived_card(owner, issue["title"])
    owner.click("task-dismiss")
    owner.ready("id:tasks-refresh")

    owner.click("nav-notes")
    owner.ready(smoke.NOTE_INPUT, token)
    owner.click("note-archive")
    owner.ready('id:create-submit label:"В архив"')
    owner.click("create-submit")
    for ui in (owner, reader):
        ui.ready("id:note-archived")
        ui.ready(smoke.NOTE_INPUT, token)
        if ui.command("find id:note-rename")["count"]:
            raise RuntimeError(f"{ui.name} can rename an archived note")
    owner.ready("id:archived-page-0")
    now = api(f"pages/{page['id']}")
    if api(f"{base}/pages") or now != dict(saved, page=dict(saved["page"], title=RENAMED, archived=True)):
        raise RuntimeError("Archiving the note changed its text or left it active")

    for ui in (owner, reader):
        links.follow_link(ui, token, "03-archived")
        archived_card(ui, issue["title"])
        ui.capture("04-archived-card")

    reader.click("task-dismiss")
    reader.ready("id:tasks-refresh")
    reader.click("nav-notes")
    reader.ready(smoke.NOTE_INPUT, token)
    api(f"{base}/members/{reader_id}", method="DELETE")
    links.follow_link(reader, token, "05-revoked")
    if reader.command("find id:note-archived")["count"]:
        # The refreshed note may already have rendered the forbidden reference as plain text.
        reader.ready(smoke.NOTE_INPUT, token)
        reader.click("nav-tasks")
    reader.ready("id:tasks-reload")
    if reader.command('find id:task-editor')["count"] or reader.command('find id:task-archived')["count"]:
        raise RuntimeError("The old link opened after team access was revoked")
    reader.capture("06-access-revoked")
    print("Old link opened a read-only archived card for both roles and stopped opening after access was revoked")


def main():
    screens = Path("target/screens/archive") / uuid.uuid4().hex[:8]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        api, space, page = smoke.seed_page(address)
        email, password = "viewer@example.test", uuid.uuid4().hex
        reader = api("auth/register", display_name="Мария Соколова", email=email, password=password)["user"]
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="viewer")
        api(f"spaces/{space['id']}/members", email=email, role="viewer")
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
             duo.window(binary, address, screens, "reader", email, password) as viewer:
            exercise(owner, viewer, api, space, page, reader["id"])
    print(f"Native archive checks passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
