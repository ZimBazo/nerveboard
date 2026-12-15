#!/usr/bin/env python3
"""Change one task's assignee in GPUI and check all three task views.

Use the native-tests build and local PostgreSQL described in native-smoke.py.
Run from the repository root.
"""

import sys
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
duo = import_module("native-duo")
smoke = duo.smoke


def row(ui, issue, name):
    label = f"{issue['key']} · {issue['title']} · Ответственный — {name}"
    return ui.element(f'role:button label:"{label}"')


def exercise(owner, api, issue, bob):
    owner.login()
    owner.click("nav-tasks")
    alice_name = issue["assignee"]["display_name"]
    row(owner, issue, alice_name)
    owner.command(f'click label:"{issue["key"]} · {issue["title"]} · Ответственный — {alice_name}"')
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
    owner.command(f'click label:"{issue["key"]} · {issue["title"]} · Ответственный — {bob["display_name"]}"')
    owner.ready(f'id:task-assignee label:"{bob["display_name"]}"')
    owner.ready("id:task-title", issue["title"])
    owner.capture("03-task-editor")
    print(f"{issue['key']} shows {bob['display_name']} in the editor, Kanban and roadmap")


def main():
    screens = Path("target/screens/issue-assignee") / uuid.uuid4().hex[:8]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        api, space, _ = smoke.seed_page(address)
        owner = api("me")
        email, password = "bob@example.test", uuid.uuid4().hex
        bob = api("auth/register", display_name="Борис Соколов", email=email, password=password)["user"]
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="member")
        api(f"spaces/{space['id']}/members", email=email, role="member")
        issue = api(f"spaces/{space['id']}/issues", title="Проверить макет",
                    status="todo", due_date="2026-12-18", assignee_id=owner["id"])
        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as ui:
            exercise(ui, api, issue, bob)
    print(f"Native issue assignee passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
