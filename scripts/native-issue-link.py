#!/usr/bin/env python3
"""Open the same issue from a note and the board as its author and a viewer in hidden macOS Kit windows.

With Compose PostgreSQL running and psql on PATH, run from the repository root
    cargo build --locked -p nerveboard-server -p nerveboard-desktop --features nerveboard-desktop/native-tests
    python3 scripts/native-issue-link.py

Screenshots go to target/screens/issue-link/<run>/.
"""

import sys
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
duo = import_module("native-duo")
smoke = duo.smoke


def seed(address, email, password):
    api, space, page = smoke.seed_page(address)
    base = f"spaces/{space['id']}"
    api("auth/register", display_name="Мария Соколова", email=email, password=password)
    for scope in (f"workspaces/{space['workspace_id']}", base):
        member = api(f"{scope}/members", email=email, role="viewer")
        if member["role"] != "viewer":
            raise RuntimeError(f"Expected a viewer in {scope}")
    for title in ("Сверить даты", "Проверить макет", "Подготовить отчёт"):
        api(f"{base}/issues", title=title, status="todo")
    return api, f"{base}/issues", f"pages/{page['id']}"


def follow_link(ui, token, phase):
    # Kit exposes the raw UUID reference on the textarea, but no separate token
    # element. The link is the only text, at the start of the first line.
    bounds = ui.element(smoke.NOTE_INPUT, token)["bounds"]
    ui.capture(f"{phase}-note")
    print(f"{phase} {ui.name} follows {token}")
    ui.command(f"click {bounds['x'] + 40} {bounds['y'] + 14}")


def click_card(ui):
    bounds = ui.element("id:board-surface")["bounds"]
    ui.command(f"click {bounds['x'] + 280} {bounds['y'] + 178}")


def exercise(owner, viewer, api, issues_path, page_path):
    # Use the same list order as the picker, with a decoy on either side.
    first, target, last = api(issues_path)
    token = f"[[issue:{target['id']}]]"
    owner.login()
    owner.ready("id:undo")
    owner.ready(smoke.NOTE_INPUT, "")
    owner.click("link-issue")
    owner.click("link-choice-1")
    owner.ready(smoke.NOTE_INPUT, token)

    # Reading the link in a second profile also waits for the WebSocket write.
    viewer.login()
    viewer.ready(smoke.NOTE_INPUT, token)
    saved_note = api(page_path)
    if not saved_note["update"] or saved_note["page"]["revision"] < 1:
        raise RuntimeError("The server did not persist the issue link")

    def open_editor(issue, phase):
        follow_link(owner, token, phase)
        owner.ready("id:task-title within=task-editor", issue["title"])
        owner.ready("id:task-save label:Сохранить within=task-editor")
        owner.capture(f"{phase}-card")

    open_editor(target, "01-first")
    owner.click("task-dismiss")
    owner.ready("id:tasks-refresh")  # Enabled only after the editor closes.
    owner.click("nav-notes")
    owner.ready(smoke.NOTE_INPUT, token)

    # The existing Tasks view still has the original title. Do not refresh it.
    new_title = "Проверить новый макет"
    renamed = api(f"issues/{target['id']}", method="PATCH", title=new_title,
                  status=target["status"], version=target["version"])
    if renamed != dict(target, title=new_title, version=target["version"] + 1):
        raise RuntimeError("Server did not rename the linked issue")
    open_editor(renamed, "02-reopened")

    # Saving through this very editor proves which UUID it is bound to.
    updated = dict(renamed, title="Макет согласован", version=renamed["version"] + 1)
    owner.click("task-title")
    owner.command("key cmd-a")
    owner.command(f"type {updated['title']}")
    owner.ready("id:task-title", updated["title"])
    owner.click("task-save")
    owner.ready("id:tasks-refresh")
    if api(issues_path) != [first, updated, last]:
        raise RuntimeError(f"Expected only {target['key']} ({target['id']}) to change after saving")

    follow_link(viewer, token, "03-readonly")
    viewer.ready("role:button id:task-dismiss label:Закрыть within=task-editor")
    viewer.capture("03-readonly-card")
    if (viewer.command("find role:button within=task-editor")["count"] != 1
            or viewer.command("find id:task-title")["count"]):
        raise RuntimeError("Viewer should only be able to close the linked card")
    viewer.click("task-dismiss")
    viewer.ready("id:tasks-refresh")
    if api(issues_path) != [first, updated, last] or api(page_path) != saved_note:
        raise RuntimeError("Unexpected change to the issues or the linked note")

    base = issues_path.removesuffix("/issues")
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": target["id"]})

    def board(ui):
        ui.click("nav-board")
        ui.ready("id:board-surface")
        ui.ready("id:board-refresh")
        ui.command("frame 3")

    board(owner)
    board(viewer)
    owner.click("pan")
    click_card(owner)
    owner.ready("id:task-title within=task-editor", updated["title"])
    owner.capture("04-board-editor")
    owner.click("task-title")
    owner.command("key cmd-a")
    changed = dict(updated, title="Готово к выпуску", version=updated["version"] + 1)
    owner.command(f"type {changed['title']}")
    owner.click("task-save")
    owner.ready("id:tasks-refresh")
    if api(issues_path) != [first, changed, last] or api(f"{base}/board") != [card]:
        raise RuntimeError("Board edit did not update just the issue linked in the note")
    owner.click("nav-notes")
    open_editor(changed, "05-after-board")
    owner.click("task-dismiss")

    # The reader's board still has the previous title.
    click_card(viewer)
    viewer.ready(f'id:task-view-title label:"{changed["title"]}"')
    if viewer.command("find role:button within=task-editor")["count"] != 1:
        raise RuntimeError("Reader has write controls")
    viewer.capture("06-board-reader")
    viewer.click("task-dismiss")
    board(viewer)
    reader = next(m["user"]["id"] for m in api(f"{base}/members") if m["role"] == "viewer")
    # Keep the same Tasks view across both role changes.
    workspace = api("workspaces")[0]["id"]
    api(f"workspaces/{workspace}/members/{reader}", method="PATCH", role="member")
    api(f"{base}/members/{reader}", method="PATCH", role="member")
    click_card(viewer)
    viewer.ready("id:task-title", changed["title"])
    viewer.click("task-dismiss")
    board(viewer)
    api(f"{base}/members/{reader}", method="PATCH", role="viewer")
    click_card(viewer)
    viewer.ready(f'id:task-view-title label:"{changed["title"]}"')
    if viewer.command("find id:task-save")["count"]:
        raise RuntimeError("Demoted reader retained write controls")
    viewer.click("task-dismiss")
    board(viewer)
    api(f"{base}/members/{reader}", method="DELETE")
    click_card(viewer)
    viewer.ready("id:tasks-reload")
    if viewer.command("find id:task-editor")["count"]:
        raise RuntimeError("Revoked reader reopened a cached card")
    viewer.capture("07-board-revoked")
    if api(page_path) != saved_note:
        raise RuntimeError("Board navigation changed the note")


def main():
    screens = Path("target/screens/issue-link") / uuid.uuid4().hex[:8]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        print(f"Server {address}, screenshots in {screens}")
        email, password = "viewer@example.test", uuid.uuid4().hex
        api, issues_path, page_path = seed(address, email, password)
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
             duo.window(binary, address, screens, "viewer", email, password) as viewer:
            exercise(owner, viewer, api, issues_path, page_path)
    print(f"Native issue link passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
