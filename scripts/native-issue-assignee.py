#!/usr/bin/env python3
"""Change one task's assignee in GPUI and check all three task views.

Code port only. Runtime requires separate authorization, an owned synthetic DB
and packaged isolated test identity; all artifacts stay in target/native-runs.
"""

import sys
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import issue_selector
duo = import_module("native-duo")
smoke = duo.smoke


def row(ui, issue, name):
    return ui.element(issue_selector(issue, name))


def exercise(owner, api, issue, bob):
    owner.login()
    owner.click("nav-tasks")
    alice_name = issue["assignee"]["display_name"]
    row(owner, issue, alice_name)
    owner.click_selector(issue_selector(issue, alice_name))
    owner.ready(f'id:task-assignee label:"{alice_name}"')
    owner.click("task-assignee")
    owner.click(f"task-assignee-{bob['id']}")
    owner.ready(f'id:task-assignee label:"{bob["display_name"]}"')
    owner.click("task-save")

    expected = dict(issue, assignee={"id": bob["id"], "display_name": bob["display_name"]},
                    version=issue["version"] + 1)
    row(owner, expected, bob["display_name"])
    owner.capture("01-kanban")
    if api(f"issues/{issue['id']}") != expected:
        raise RuntimeError("Saving the assignee changed the wrong task or other fields")

    owner.ready('role:button label:"Дорожная карта"')
    owner.command('click role:button label:"Дорожная карта"')
    row(owner, expected, bob["display_name"])
    owner.capture("02-roadmap")
    owner.click_selector(issue_selector(expected, bob["display_name"]))
    owner.ready(f'id:task-assignee label:"{bob["display_name"]}"')
    owner.ready("id:task-title", issue["title"])
    owner.capture("03-task-editor")
    print(f"{issue['key']} shows {bob['display_name']} in the editor, Kanban and roadmap")
    owner.click("task-dismiss")
    return expected


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        screens = binary.parent.parent / "screens"
        api, space, _ = smoke.seed_page(address)
        owner = api("me")
        email, password = "bob@example.test", uuid.uuid4().hex
        bob = api("auth/register", display_name="Борис Соколов", email=email, password=password)["user"]
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="member")
        api(f"spaces/{space['id']}/members", email=email, role="member")
        issue = api(f"spaces/{space['id']}/issues", title="Проверить макет",
                    status="todo", due_date="2026-12-18", assignee_id=owner["id"])
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as ui:
            expected = exercise(ui, api, issue, bob)
            profile = ui.profile
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD,
                        profile=profile) as ui:
            ui.login()
            ui.click("nav-tasks")
            ui.click_selector(issue_selector(expected, bob["display_name"]))
            ui.ready(f'id:task-assignee label:"{bob["display_name"]}"')
            ui.ready("id:task-title within=task-editor", expected["title"])
            ui.capture("04-restart")
            ui.click("task-dismiss")
        if api(f"issues/{issue['id']}") != expected:
            raise RuntimeError("Restart changed the assigned task")
    print(f"Native issue assignee passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
