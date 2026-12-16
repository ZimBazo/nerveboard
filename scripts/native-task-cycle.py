#!/usr/bin/env python3
"""Two editors change the same task from a note and board, then resolve a conflict."""
import sys
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
links = import_module("native-issue-link")
assignees = import_module("native-issue-assignee")
duo, smoke = links.duo, links.smoke


def exercise(a, b, api, base, bob):
    issue = api(f"{base}/issues", title="Подготовить макет", status="todo",
                start_date="2026-12-16", due_date="2026-12-18")
    token = f"[[issue:{issue['id']}]]"
    api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
        kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    a.login()
    a.ready("id:undo")
    a.click("link-issue")
    a.click("link-choice-0")
    a.ready(smoke.NOTE_INPUT, token)
    b.login()
    b.ready(smoke.NOTE_INPUT, token)
    links.follow_link(a, token, "01-before")
    a.ready("id:task-title", issue["title"])
    b.click("nav-board")
    b.ready("id:board-refresh")
    b.command("frame 3")
    links.click_card(b)
    b.ready("id:task-title", issue["title"])
    b.command('click role:button label:"В работе" within=task-editor')
    a.click("task-assignee")
    a.click(f"task-assignee-{bob['id']}")
    a.click("task-save")
    a.ready("id:tasks-refresh")
    b.click("task-save")
    b.ready("id:task-rebase")
    b.capture("02-conflict")
    b.click("task-rebase")
    b.ready(f'id:task-assignee label:"{bob["display_name"]}"')
    b.click("task-save")
    b.ready("id:tasks-refresh")
    expected = dict(issue, status="in_progress", version=issue["version"] + 2,
                    assignee={"id": bob["id"], "display_name": bob["display_name"]})
    if api(f"{base}/issues") != [expected]:
        raise RuntimeError("Rebase changed the dates, assignment or status")
    b.click("nav-notes")
    links.follow_link(b, token, "03-rebased")
    b.ready("id:task-title", issue["title"])
    b.command('click role:button label:"Готово" within=task-editor')
    b.click("task-save")
    b.ready("id:tasks-refresh")
    expected.update(status="done", version=expected["version"] + 1)
    if api(f"{base}/issues") != [expected]:
        raise RuntimeError("Expected exactly one finished task")
    for ui in (a, b):
        ui.click("tasks-refresh")
        assignees.row(ui, expected, bob["display_name"])
        ui.command('click role:button label:"Дорожная карта"')
        assignees.row(ui, expected, bob["display_name"])
        ui.capture("04-roadmap")
        ui.click("nav-board")
        ui.ready("id:board-refresh")
        ui.command("frame 3")
        ui.capture("05-board")
        links.click_card(ui)
        ui.ready(f'id:task-assignee label:"{bob["display_name"]}"')
        ui.ready("id:task-title", issue["title"])
    print(f"Both clients reopened {issue['key']} with dates and assignment preserved")


def main():
    screens = Path("target/screens/task-cycle") / uuid.uuid4().hex[:8]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        api, space, _ = smoke.seed_page(address)
        email, password = "bob@example.test", uuid.uuid4().hex
        bob = api("auth/register", display_name="Борис Соколов", email=email, password=password)["user"]
        base = f"spaces/{space['id']}"
        for scope in (f"workspaces/{space['workspace_id']}", base):
            api(f"{scope}/members", email=email, role="member")
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as a, \
             duo.window(binary, address, screens, "peer", email, password) as b:
            exercise(a, b, api, base, bob)
    print(f"Native task cycle passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
