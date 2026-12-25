#!/usr/bin/env python3
"""Note/board task conflict and restart; code/pure port, runtime separately authorized."""
import sys
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note
links = import_module("native-issue-link")
assignees = import_module("native-issue-assignee")
duo, smoke = links.duo, links.smoke


def exercise(a, b, api, base, bob, page_path):
    issue = api(f"{base}/issues", title="Подготовить макет", status="todo",
                start_date="2026-12-16", due_date="2026-12-18")
    canonical_uuid(issue["id"])
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    if card["kind"]["issue_id"] != issue["id"]:
        raise RuntimeError("Board and note must use the same canonical task UUID")
    markers = [("p", 0, issue["id"])]
    a.login()
    note(a, [""], ids=["p"])
    a.at_start()
    a.click("link-issue")
    a.click("link-choice-0")
    note(a, ["\ufffc"], ids=["p"], tasks=markers)
    b.login()
    note(b, ["\ufffc"], ids=["p"], tasks=markers)
    saved = api(page_path)
    if not saved["update"] or saved["page"]["revision"] != 1:
        raise RuntimeError("Expected one acknowledged native task embed")
    links.follow_link(a, issue["id"], "01-before")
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
    note(b, ["\ufffc"], ids=["p"], tasks=markers)
    links.follow_link(b, issue["id"], "03-rebased")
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
        ui.click("task-dismiss")
    if (api(f"issues/{issue['id']}") != expected or api(f"{base}/board") != [card]
            or api(page_path) != saved):
        raise RuntimeError("Task cycle changed canonical identity or board references")
    print(f"Both clients reopened {issue['key']} with dates and assignment preserved")
    return expected, card, saved


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        screens = binary.parent.parent / "screens"
        api, space, page = smoke.seed_page(address)
        email, password = "bob@example.test", uuid.uuid4().hex
        bob = api("auth/register", display_name="Борис Соколов", email=email, password=password)["user"]
        base = f"spaces/{space['id']}"
        for scope in (f"workspaces/{space['workspace_id']}", base):
            api(f"{scope}/members", email=email, role="member")
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as a, \
             duo.window(binary, address, screens, "peer", email, password) as b:
            expected, card, saved = exercise(a, b, api, base, bob, f"pages/{page['id']}")
            profiles = a.profile, b.profile
        if (saved["page"]["id"] != page["id"] or saved["page"]["revision"] != 1
                or api(f"pages/{page['id']}") != saved):
            raise RuntimeError("Task cycle must retain one canonical note/embed")
        for name, email, secret, profile in (("owner", smoke.EMAIL, smoke.PASSWORD, profiles[0]),
                                              ("peer", email, password, profiles[1])):
            with duo.window(binary, address, screens, name, email, secret, profile=profile) as ui:
                ui.login()
                state = note(ui, ["\ufffc"], ids=["p"], tasks=[("p", 0, expected["id"])])
                if state["can_undo"] or state["can_redo"]:
                    raise RuntimeError("Restarted note must have empty history")
                links.follow_link(ui, expected["id"], "06-restart")
                ui.ready("id:task-title within=task-editor", expected["title"])
                ui.ready(f'id:task-assignee label:"{bob["display_name"]}"')
                ui.click("task-dismiss")
        if (api(f"pages/{page['id']}") != saved or api(f"{base}/issues") != [expected]
                or api(f"issues/{expected['id']}") != expected or api(f"{base}/board") != [card]):
            raise RuntimeError("Restart changed the note, task fields or board UUID")
    print(f"Native task cycle passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
