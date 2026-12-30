#!/usr/bin/env python3
"""Studio filters and links in two hidden, isolated GPUI windows.

Requires explicit GUI/DB authorization, TEST_DATABASE_URL for a fresh local
PG18 instance, psql, the server binary and the signed debug test bundle.
"""

import os
import subprocess
import sys
import time
from datetime import date, timedelta
from importlib import import_module

sys.dont_write_bytecode = True
import accept_macos as acceptance
import native_identity as identity
from native_task_observation import note

roles = import_module("native-settings-roles")
duo = import_module("native-duo")
smoke = duo.smoke


def fixture(address, email, today):
    # Keep the owner's API session separate from the member in the GPUI client.
    api, space, first = smoke.seed_page(address, email="owner-" + email)
    base = f"spaces/{space['id']}"
    workspace = f"workspaces/{space['workspace_id']}"
    owner = api("me")["id"]
    member = api("auth/register", display_name="Борис Соколов", email=email, password=smoke.PASSWORD)["user"]
    empty = api(workspace + "/spaces", name="Новый проект")
    for scope in (workspace, base, f"spaces/{empty['id']}"):
        grant = api(scope + "/members", email=email, role="member")
        if grant["user"] != member or grant["role"] != "member":
            raise RuntimeError("Unexpected Studio member grant")
    for title in ("Выбор макета", "План выпуска", "Интервью с командой"):
        api(base + "/pages", title=title)
    old_page = api(base + "/pages", title="Архивная заметка")
    api(f"pages/{old_page['id']}/archive", method="POST")
    for title, status, days, user_id in (
        ("Согласовать дату показа", "in_progress", 0, member["id"]),
        ("Подготовить каталог работ", "todo", 1, member["id"]),
        ("Проверить цветопробу и согласовать с типографией формат обложки для весеннего выпуска", "todo", 2, member["id"]),
        ("Сверить подписи с авторами", "in_progress", 3, owner),
        ("Уточнить стоимость печати", "backlog", None, None),
        ("Отобрать фотографии", "done", -1, member["id"]),
        ("Выбрать шрифт", "done", -2, owner),
    ):
        due = (today + timedelta(days=days)).isoformat() if days is not None else None
        api(base + "/issues", title=title, status=status, due_date=due, assignee_id=user_id)
    old_issue = api(base + "/issues", title="Архивная задача", status="todo",
                    due_date=(today - timedelta(days=3)).isoformat(), assignee_id=member["id"])
    api(f"issues/{old_issue['id']}/archive", version=old_issue["version"])
    pages, issues = api(base + "/pages"), api(base + "/issues")
    if len(pages) != 4 or pages[0] != first or len(issues) != 7:
        raise RuntimeError("Unexpected active resources after archiving one note and one task")
    if [issue.get("assignee", {}).get("id") for issue in issues[:5]] != [member["id"]] * 3 + [owner, None]:
        raise RuntimeError("Unexpected assignment of the five open Studio tasks")
    return api, base, pages, issues, member, f"spaces/{empty['id']}"


def button(ui, name):
    element = ui.element("role:button id:" + name)
    bounds = element["bounds"]
    if not element["label"]:
        raise RuntimeError(f"{ui.name}: unnamed button {name}")
    for axis, size in (("x", "width"), ("y", "height")):
        if bounds[size] <= 0 or bounds[axis] < -1 or bounds[axis] + bounds[size] > ui.window[size] + 1:
            raise RuntimeError(f"{ui.name}: {name} outside window {bounds}")
    return element["label"]


def open_studio(ui):
    if button(ui, "nav-studio") != "Студия":
        raise RuntimeError("Studio is missing its navigation label")
    ui.click("nav-studio")
    button(ui, "studio-refresh")
    roles.absent(ui, "shell-error", "editor", "task-editor")


def check_issues(ui, expected):
    # Match the full accessible titles, including off-screen and visually truncated rows.
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        buttons = ui.command("find role:button")["elements"]
        rows = [item for item in buttons if item["path"] and item["path"][-1].startswith("studio-issue-")]
        labels = {item["path"][-1]: item["label"] or "" for item in rows}
        if len(rows) == len(expected) and all(
            labels.get(f"studio-issue-{idx}", "").startswith(f"{issue['key']} · {issue['title']} · ")
            for idx, issue in enumerate(expected)
        ):
            return
        ui.command("wait 100")
    ui.capture("unexpected-issues")
    raise RuntimeError(f"{ui.name}: expected {[i['key'] for i in expected]}, found {list(labels)}")


def filters(ui, issues, today):
    mine = issues[:3]
    check_issues(ui, mine)
    if button(ui, "studio-scope") != "Вся команда":
        raise RuntimeError("Expected personal tasks at first entry")
    ui.capture("01-studio")
    ui.click("studio-scope")
    check_issues(ui, issues[:5])
    if button(ui, "studio-scope") != "Мои задачи":
        raise RuntimeError("Team view has no action to return to personal tasks")
    ui.capture("02-team")
    ui.click("studio-scope")
    check_issues(ui, mine)
    week = [button(ui, f"studio-day-{index}") for index in range(7)]
    day = f"studio-day-{today.weekday()}"
    ui.click(day)
    check_issues(ui, mine[:1])
    ui.capture("03-today")
    ui.click(day)
    check_issues(ui, mine)
    ui.click("studio-previous")
    if button(ui, day) == week[today.weekday()]:
        raise RuntimeError("The calendar did not move to the previous week")
    ui.click(day)
    ui.ready('id:studio-empty-issues label:"На этот день открытых задач нет."')
    check_issues(ui, [])
    ui.click("studio-today")
    check_issues(ui, mine)
    if button(ui, day) != week[today.weekday()]:
        raise RuntimeError("The calendar did not return to the current week")


def open_task(ui, issue, *, capture=False):
    button(ui, "studio-issue-0")
    ui.click("studio-issue-0")
    ui.ready("id:task-title within=task-editor", issue["title"])
    ui.ready(f'id:task-assignee label:"{issue["assignee"]["display_name"]}"')
    if not ui.element("id:task-title")["focused"]:
        raise RuntimeError("Opening a task must focus its title")
    if capture:
        ui.capture("05-task")
    ui.click("task-dismiss")
    ui.ready("id:tasks-refresh")


def exercise(ui, api, base, pages, issues, member, empty_base, today):
    ui.login()
    note(ui, [""], ids=["p"])
    if ui.element("id:note-title")["label"] != pages[0]["title"]:
        raise RuntimeError("Login should open the first note")
    ui.click("settings")
    ui.ready(f'id:profile-email label:"{member["email"]}"')
    ui.ready(f'id:profile-name label:"{member["display_name"]}"')
    ui.ready('id:profile-team label:"Запуск · Участник"')
    ui.click("settings-close")
    ui.click("page-1")
    ui.ready('id:note-title label:"Выбор макета"')
    note(ui, [""], ids=["p"])
    open_studio(ui)
    filters(ui, issues, today)

    if [button(ui, f"studio-page-{i}") for i in range(3)] != [pages[i]["title"] for i in (1, 0, 2)]:
        raise RuntimeError("Expected the recently opened notes followed by another active note")
    ui.click("studio-page-0")
    ui.ready('id:note-title label:"Выбор макета"')
    note(ui, [""], ids=["p"])
    if not ui.element(smoke.NOTE_INPUT)["focused"]:
        raise RuntimeError("Opening a note must focus the editor")
    ui.capture("04-page")
    open_studio(ui)
    if "2 из 7" not in button(ui, "studio-progress"):
        raise RuntimeError("Project progress should include completed tasks and exclude archived tasks")
    ui.click("studio-progress")
    ui.ready("id:tasks-refresh")
    open_studio(ui)
    ui.click("studio-board")
    ui.ready("id:board-surface")
    ui.ready("id:board-refresh")
    open_studio(ui)
    check_issues(ui, issues[:3])
    issue = issues[0]
    open_task(ui, issue, capture=True)
    open_studio(ui)
    check_issues(ui, issues[:3])
    if api(base + "/issues") != issues or api(base + "/pages") != pages:
        raise RuntimeError("Studio navigation wrote data")

    changed = "Подтвердить дату показа с командой"
    updated = api("issues/" + issue["id"], method="PATCH", title=changed, status=issue["status"],
                  start_date=issue["start_date"], due_date=issue["due_date"], version=issue["version"])
    if updated != dict(issue, title=changed, version=issue["version"] + 1):
        raise RuntimeError("Unexpected task update")
    issues[0] = updated
    ui.click("studio-refresh")
    check_issues(ui, issues[:3])
    open_task(ui, updated)

    ui.click("space-1")
    ui.ready('id:empty-create label:"Создать заметку"')
    open_studio(ui)
    ui.ready('id:studio-empty-issues label:"Открытых задач пока нет."')
    check_issues(ui, [])
    roles.absent(ui, "studio-page-0")
    ui.capture("06-empty")
    ui.click("space-0")
    note(ui, [""], ids=["p"])
    open_studio(ui)
    check_issues(ui, issues[:3])
    if api(base + "/issues") != issues or api(base + "/pages") != pages:
        raise RuntimeError("Unexpected writes after the external update")

    api(f"{base}/members/{member['id']}", method="DELETE")
    ui.click("studio-refresh")
    ui.ready(roles.DENIED)
    ui.ready('id:space-0 label:"Новый проект"')
    ui.ready('id:empty-create label:"Создать заметку"')
    roles.absent(ui, "space-1", "page-0", "studio-issue-0", "studio-page-0", "editor", "task-editor")
    ui.capture("07-revoked")

    # A colleague creates the first page while this space has no active editor.
    open_studio(ui)
    ui.ready('id:studio-empty-issues label:"Открытых задач пока нет."')
    api(empty_base + "/pages", title="Первая заметка коллеги")
    ui.click("studio-refresh")
    ui.ready('id:studio-page-0 label:"Первая заметка коллеги"')
    ui.click("nav-notes")
    ui.ready('id:note-title label:"Первая заметка коллеги"')
    note(ui, [""], ids=["p"])
    if not ui.element(smoke.NOTE_INPUT)["focused"]:
        raise RuntimeError("First new note did not receive focus")


def viewport(ui, size):
    width, height = map(int, size.split("x"))
    ui.command(f"resize {width} {height}")
    ui.command("frame 3")
    current, = ui.command("windows")["windows"]
    if current["visible"] or current["denied"] or current["id"] != ui.window["id"]:
        raise RuntimeError("Expected the same hidden Studio window after resize")
    if (current["width"], current["height"]) != (width, height):
        raise RuntimeError(f"{ui.name}: unexpected viewport {current['width']}×{current['height']}")
    ui.window = current


def main():
    url = acceptance.database_url()
    env = acceptance.environment()
    os.environ.clear()
    os.environ.update(env, TEST_DATABASE_URL=url)
    binaries = {path: acceptance.sha256(path) for path in (identity.CLIENT, smoke.SERVER)}
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", identity.APP], check=True, env=env)
    acceptance.check_database(url, sys.stdout.buffer)
    with duo.pinned_client() as binary:
        screens = binary.parent.parent / "screens"
        print(f"Studio screenshots in {screens}", flush=True)
        if acceptance.sha256(binary) != binaries[identity.CLIENT]:
            raise RuntimeError("Pinned client differs from the signed test bundle")
        try:
            with smoke.isolated_server() as address:
                for size in ("1240x800", "960x640"):
                    today = date.today()
                    email = "boris-" + size + "@example.test"
                    data = fixture(address, email, today)
                    with duo.window(binary, address, screens, size, email, smoke.PASSWORD) as ui:
                        viewport(ui, size)
                        exercise(ui, *data, today)
                    print(f"Passed {size}: scope, day, week, note, progress, board, task, refresh, empty space, return, revocation, first new note",
                          flush=True)
        finally:
            acceptance.check_database(url, sys.stdout.buffer)
        acceptance.check_binaries(binaries)
        identity.verify_pinned_client(binary)


if __name__ == "__main__":
    main()
