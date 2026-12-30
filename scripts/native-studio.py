#!/usr/bin/env python3
"""Studio calendar, project overview and task cards in two hidden GPUI windows.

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
from native_task_observation import issue_selector, note

roles = import_module("native-settings-roles")
duo = import_module("native-duo")
smoke = duo.smoke
COVERS = {"spectrum": "Спектр", "prism": "Призма", "silver": "Серебро", "none": "Без фона"}
WIDGETS = {"progress": "Ход проекта", "dates": "Неделя", "load": "Загрузка",
           "pages": "Продолжить", "tasks": "Задачи"}
SECOND_SPACE = "Новый проект оформления каталога весенней выставки"


def fixture(address, email, today):
    # Keep the owner's API session separate from the member in the GPUI client.
    api, space, first = smoke.seed_page(address, email="owner-" + email)
    base = f"spaces/{space['id']}"
    workspace = f"workspaces/{space['workspace_id']}"
    owner = api("me")["id"]
    member = api("auth/register", display_name="Борис Соколов", email=email, password=smoke.PASSWORD)["user"]
    empty = api(workspace + "/spaces", name=SECOND_SPACE)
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


def check_cover(ui, cover, *, focused=False):
    trigger = ui.element(f'role:button id:studio-cover label:"Обложка Студии · {COVERS[cover]}"')
    if focused and not trigger["focused"]:
        raise RuntimeError("Closing the cover menu must return focus to the palette")
    roles.absent(ui, "studio-cover-spectrum")


def open_menu(ui, name, selector):
    trigger = ui.element("role:button id:" + name)["bounds"]
    ui.click(name)
    menu = ui.element(selector)["bounds"]
    right = menu["x"] + menu["width"]
    bottom = trigger["y"] + trigger["height"]
    if (abs(right - (trigger["x"] + trigger["width"])) > 2
            or not bottom - 1 <= menu["y"] <= bottom + 8
            or menu["y"] + menu["height"] > ui.window["height"] + 1):
        raise RuntimeError(f"{ui.name}: menu {menu} must open below {name} {trigger}")


def open_covers(ui, selected):
    open_menu(ui, "studio-cover", 'role:menu label:"Обложка Студии"')
    roles.absent(ui, "studio-widgets-menu")
    for key, title in COVERS.items():
        item = ui.element(f'id:studio-cover-{key} label:"{title}"')
        if item.get("selected") != (key == selected):
            raise RuntimeError(f"{ui.name}: expected only {selected} to be marked in the cover menu")


def choose_cover(ui, current, cover):
    open_covers(ui, current)
    ui.click("studio-cover-" + cover)
    check_cover(ui, cover, focused=True)


def covers(ui):
    check_cover(ui, "spectrum")
    button(ui, "studio-cover")
    open_covers(ui, "spectrum")
    ui.capture("14-cover-menu")
    ui.command("key escape")
    check_cover(ui, "spectrum", focused=True)
    ui.click("studio-cover")
    ui.ready("id:studio-cover-spectrum")
    # The checkmark denotes the saved cover. The first Down highlights the first item.
    ui.command("key down down down enter")
    check_cover(ui, "silver", focused=True)
    ui.capture("15-cover-silver")
    for current, key in (("silver", "none"), ("none", "prism")):
        choose_cover(ui, current, key)
        ui.capture("15-cover-" + key)


def check_widgets(ui, hidden, focus):
    for key, title in WIDGETS.items():
        # The last visible widget stays checked and disabled. Window.element skips it.
        items = ui.command(f'find id:studio-widget-{key} label:"{title}"')["elements"]
        if len(items) != 1 or not items[0]["visible"]:
            raise RuntimeError(f"{ui.name}: missing widget option {title}")
        item = items[0]
        checked = key not in hidden
        locked = checked and len(hidden) == len(WIDGETS) - 1
        focused = (item["focused"] is True) if locked else item["focused"]
        if (item.get("checked") is not checked or bool(item["disabled"]) != locked
                or focused is not (key == focus)):
            ui.capture("unexpected-widget")
            raise RuntimeError(f"{ui.name}: {title} checked={item.get('checked')}, disabled={item['disabled']}, "
                               f"focused={item['focused']} with hidden={hidden}, focus={focus}")


def open_widgets(ui):
    open_menu(ui, "studio-widgets", 'id:studio-widgets-menu label:"Виджеты"')
    roles.absent(ui, "studio-cover-spectrum")


def close_widgets(ui):
    ui.command("key escape")
    roles.absent(ui, "studio-widgets-menu", "studio-widgets-error")
    if not ui.element("id:studio-widgets")["focused"]:
        raise RuntimeError("Closing widget settings must return focus to their button")


def widgets(ui, mine, day):
    if button(ui, "studio-widgets") != "Настроить виджеты":
        raise RuntimeError("Missing widget settings label")
    open_widgets(ui)
    check_widgets(ui, set(), "progress")
    ui.capture("17-widgets")
    open_covers(ui, "prism")
    open_widgets(ui)
    ui.command("key end space")
    check_widgets(ui, {"tasks"}, "tasks")
    close_widgets(ui)
    roles.absent(ui, "studio-tasks", "studio-new-task", "studio-issue-0")
    ui.click(day)
    check_issues(ui, mine[:1])
    ui.capture("18-widgets-day")
    ui.click(day)
    roles.absent(ui, "studio-issue-0", "studio-tasks")
    ui.click(day)
    check_issues(ui, mine[:1])

    open_widgets(ui)
    ui.command("key down enter")
    ui.click("studio-widget-load")
    ui.click("studio-widget-pages")
    hidden = {"tasks", "dates", "load", "pages"}
    check_widgets(ui, hidden, "pages")
    ui.command("key home")
    check_widgets(ui, hidden, "dates")
    ui.capture("19-widgets-locked")
    close_widgets(ui)
    roles.absent(ui, "studio-scope", day, "studio-tasks", "studio-issue-0", "studio-pages", "studio-load")
    button(ui, "studio-progress")
    ui.capture("20-widgets-progress")

    open_widgets(ui)
    for key in ("pages", "load", "tasks"):
        ui.click("studio-widget-" + key)
    check_widgets(ui, {"dates"}, "tasks")
    close_widgets(ui)
    roles.absent(ui, day, "studio-previous")
    check_issues(ui, mine)
    ui.capture("21-widgets-tasks")
    open_widgets(ui)
    ui.click("studio-widget-dates")
    check_widgets(ui, set(), "dates")
    close_widgets(ui)
    if ui.element("id:" + day).get("selected") is not False:
        raise RuntimeError("Hiding the week did not clear the previously selected day")
    check_issues(ui, mine)


def check_long_heading(ui):
    right = 0
    for name in ("studio-project", "studio-cover", "studio-widgets"):
        bounds = ui.element("role:button id:" + name)["bounds"]
        if bounds["x"] < right or bounds["x"] + bounds["width"] > ui.window["width"] + 1:
            raise RuntimeError(f"{ui.name}: {name} overlaps another heading action or leaves the window")
        right = bounds["x"] + bounds["width"]


def check_issues(ui, expected, section="studio"):
    # Match the full accessible titles, including off-screen and visually truncated rows.
    prefix = section + "-issue-"
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        buttons = ui.command("find role:button")["elements"]
        rows = [item for item in buttons if item["path"] and item["path"][-1].startswith(prefix)]
        labels = {item["path"][-1]: item["label"] or "" for item in rows}
        if len(rows) == len(expected) and all(
            labels.get(f"{prefix}{idx}", "").startswith(f"{issue['key']} · {issue['title']} · ")
            for idx, issue in enumerate(expected)
        ):
            return
        ui.command("wait 100")
    ui.capture("unexpected-issues")
    raise RuntimeError(f"{ui.name}: expected {[i['key'] for i in expected]}, found {list(labels)}")


def open_project(ui, count, name="Запуск", *, keyboard=False):
    if button(ui, "studio-project") != "Открыть проект · " + name:
        raise RuntimeError("Project link lost the full space name")
    if keyboard:
        ui.command("key enter")
    else:
        ui.click("studio-project")
    ui.ready(f'id:project-title label:"{name}"')
    ui.ready(f'id:project-count label:"Открытых задач · {count}"')
    if not ui.element('role:button id:project-back label:"В Студию"')["focused"]:
        raise RuntimeError("Expected focus on the way back to Studio")
    if button(ui, "project-tasks") != "Задачи" or button(ui, "project-board") != "Доска":
        raise RuntimeError("Missing project navigation")
    roles.absent(ui, "studio-widgets", "studio-scope", "studio-issue-0", "studio-new-task")


def back_in_studio(ui):
    if not ui.element("id:studio-project")["focused"]:
        raise RuntimeError("Leaving the project must return focus to the space name")
    roles.absent(ui, "project-title", "project-count", "project-issue-0", "project-page-0")


def project_calendar(ui, issues, day):
    week = button(ui, day)
    open_project(ui, 5)
    check_cover(ui, "prism")
    check_issues(ui, issues[:4], "project")
    ui.capture("24-project")
    # The personal calendar is empty, but the project includes the owner's task.
    open_task(ui, issues[3], 3, section="project")
    ui.command("key escape")
    roles.absent(ui, "task-editor")
    if not ui.element("id:project-issue-3")["focused"]:
        raise RuntimeError("Expected focus on the project's task after Esc")
    ui.command("key escape")
    back_in_studio(ui)
    open_project(ui, 5, keyboard=True)
    open_covers(ui, "prism")
    ui.command("key escape")
    check_cover(ui, "prism", focused=True)
    ui.ready("id:project-title")
    ui.command("key escape")
    back_in_studio(ui)
    if (button(ui, day) != week or not ui.element("id:" + day)["selected"]
            or button(ui, "studio-scope") != "Вся команда"):
        raise RuntimeError("Project navigation changed the selected week, day or personal scope")
    ui.ready('id:studio-empty-issues label:"На этот день открытых задач нет."')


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
    covers(ui)
    check_issues(ui, mine[:1])
    ui.click(day)
    check_issues(ui, mine)
    widgets(ui, mine, day)
    ui.click("studio-previous")
    if button(ui, day) == week[today.weekday()]:
        raise RuntimeError("The calendar did not move to the previous week")
    ui.click(day)
    ui.ready('id:studio-empty-issues label:"На этот день открытых задач нет."')
    check_issues(ui, [])
    project_calendar(ui, issues, day)
    ui.click("studio-today")
    check_issues(ui, mine)
    if button(ui, day) != week[today.weekday()]:
        raise RuntimeError("The calendar did not return to the current week")


def open_task(ui, issue, index=0, *, section="studio"):
    row = f"{section}-issue-{index}"
    button(ui, row)
    ui.click(row)
    ui.ready("id:task-title within=task-editor", issue["title"])
    ui.ready(f'id:task-assignee label:"{issue["assignee"]["display_name"]}"')
    if not ui.element("id:task-title")["focused"]:
        raise RuntimeError("Opening a task must focus its title")


def returned(ui, issues, focus="studio-issue-0"):
    check_issues(ui, issues)
    ui.ready("id:studio-refresh")
    roles.absent(ui, "task-editor", "tasks-refresh")
    if not ui.element("id:" + focus)["focused"]:
        raise RuntimeError(f"Closing a Studio card should return focus to {focus}")


def draft(ui, title, assignee):
    button(ui, "studio-new-task")
    ui.click("studio-new-task")
    if not ui.element("id:task-title within=task-editor", "")["focused"]:
        raise RuntimeError("New task must focus its empty title")
    ui.ready(f'id:task-assignee label:"{assignee}"')
    ui.fill("task-title", title)


def create_tasks(ui, api, base, issues, member, today):
    # The same weekday next week is outside all fixture tasks, even on Sundays.
    due = today + timedelta(days=7)
    day = f"studio-day-{due.weekday()}"
    ui.click("studio-next")
    ui.click(day)
    check_issues(ui, [])
    draft(ui, "Отменённая задача", member["display_name"])
    ui.click("task-dismiss")
    roles.absent(ui, "task-editor")
    if not ui.element("id:studio-new-task")["focused"]:
        raise RuntimeError("Cancelling a draft should return focus to the new task button")
    if api(base + "/issues") != issues:
        raise RuntimeError("Cancelled Studio draft wrote data")

    created = []
    owner = issues[3]["assignee"]
    for title, person in (("Проверить макет", member), ("Отправить в печать", owner)):
        if person == owner:
            ui.click("studio-scope")
            draft(ui, title, "Без ответственного")
            ui.click("task-assignee")
            ui.click(f"task-assignee-{owner['id']}")
            ui.ready(f'id:task-assignee label:"{owner["display_name"]}"')
            ui.capture("08-calendar-draft")
        else:
            draft(ui, title, member["display_name"])
        ui.click("task-save")
        count = len(created) + 1
        ui.ready(f'id:studio-progress label:"Ход проекта · 2 из {len(issues) + count} готово. Открыть задачи"')
        roles.absent(ui, "task-editor")
        if not ui.element("id:studio-new-task")["focused"]:
            raise RuntimeError("Saving a draft should return focus to the new task button")
        rows = api(base + "/issues")
        if len(rows) != len(issues) + count or rows[:-1] != issues + created:
            raise RuntimeError("Saving a draft should add exactly one task and leave earlier tasks unchanged")
        issue = rows[-1]
        if (issue["title"] != title or issue["due_date"] != due.isoformat() or issue["start_date"] is not None
                or issue["assignee"]["id"] != person["id"] or api("issues/" + issue["id"]) != issue):
            raise RuntimeError("Saved task lost its date, assignee or server identity")
        created.append(issue)
        check_issues(ui, created)
        if not button(ui, day).endswith(f"В плане задач — {count}"):
            raise RuntimeError("Calendar count did not update after saving")
    ui.capture("09-calendar-tasks")
    ui.click("studio-scope")
    check_issues(ui, created[:1])
    return created, day


def edit_tasks(ui, api, base, issues, created, day):
    ui.click("studio-scope")
    check_issues(ui, created)
    week = button(ui, day)
    first, second = created
    open_task(ui, second, 1)
    ui.command("key cmd-a")
    ui.command("type Проверить оттиск")
    ui.ready("id:task-title", "Проверить оттиск")
    ui.command("key escape")
    returned(ui, created, "studio-issue-1")
    if api(base + "/issues") != issues + created:
        raise RuntimeError("Esc wrote a cancelled task edit")

    open_task(ui, second, 1)
    renamed = dict(second, title="Отправить каталог в печать", version=second["version"] + 1)
    ui.command("key cmd-a")
    ui.command("type " + renamed["title"])
    ui.ready("id:task-title", renamed["title"])
    ui.click("task-save")
    returned(ui, [first, renamed], "studio-issue-1")
    if button(ui, day) != week or button(ui, "studio-scope") != "Мои задачи":
        raise RuntimeError("Editing a task changed the calendar week or team filter")
    if api(base + "/issues") != issues + [first, renamed]:
        raise RuntimeError("Saving must rename only the selected task and keep its ID")
    ui.capture("11-calendar-renamed")

    open_task(ui, first)
    ui.command('click role:button label:"Готово" within=task-editor')
    ui.click("task-save")
    returned(ui, [renamed], day)
    done = dict(first, status="done", version=first["version"] + 1)
    ui.ready(f'id:studio-progress label:"Ход проекта · 3 из {len(issues) + 2} готово. Открыть задачи"')
    open_task(ui, renamed)
    ui.click("task-archive")
    ui.ready('id:studio-empty-issues label:"На этот день открытых задач нет."')
    returned(ui, [], day)
    ui.ready(f'id:studio-progress label:"Ход проекта · 3 из {len(issues) + 1} готово. Открыть задачи"')
    archived = dict(renamed, archived=True, version=renamed["version"] + 1)
    if api(base + "/issues") != issues + [done] or api("issues/" + renamed["id"]) != archived:
        raise RuntimeError("Completing or archiving changed the wrong task")
    if not button(ui, day).endswith("В плане задач — 0"):
        raise RuntimeError("Completed and archived tasks remained in the calendar")
    ui.capture("12-calendar-empty")


def read_only(ui, api, base, member, issue, today):
    ui.click("studio-today")
    open_task(ui, issue)
    ui.command('click role:button label:"Готово" within=task-editor')
    api(f"{base}/members/{member['id']}", method="PATCH", role="viewer")
    ui.click("task-save")
    ui.ready('id:task-error label:"Не удалось сохранить задачу. Недостаточно прав."')
    ui.ready("id:task-title", issue["title"])
    ui.click("task-dismiss")
    ui.ready(roles.DENIED)
    open_studio(ui)
    ui.click(f"studio-day-{today.weekday()}")
    check_issues(ui, [issue])
    ui.click("studio-issue-0")
    ui.ready(f'id:task-view-title label:"{issue["title"]}" within=task-editor')
    ui.ready("role:button id:task-dismiss label:Закрыть within=task-editor")
    roles.absent(ui, "studio-new-task", "task-title", "task-save", "task-archive")
    ui.capture("13-calendar-viewer")
    ui.click("task-dismiss")
    returned(ui, [issue])
    if api("issues/" + issue["id"]) != issue:
        raise RuntimeError("A denied edit or read-only card changed the task")


def project_archive(ui, api, base, member, today, day):
    original = api(base + "/issues")
    issue = api(base + "/issues", title="Проверить старую заявку", status="todo",
                due_date=(today - timedelta(days=1)).isoformat(), assignee_id=member["id"])
    open_project(ui, 6)
    open_task(ui, issue, section="project")
    ui.click("task-archive")
    ui.ready('id:project-count label:"Открытых задач · 5"')
    if not ui.element("id:project-tasks")["focused"]:
        raise RuntimeError("Archiving the selected project task must focus Tasks")
    if (api("issues/" + issue["id"]) != dict(issue, archived=True, version=issue["version"] + 1)
            or api(base + "/issues") != original):
        raise RuntimeError("Project archive changed the wrong task")
    ui.click("project-back")
    back_in_studio(ui)
    if not ui.element("id:" + day)["selected"] or button(ui, "studio-scope") != "Мои задачи":
        raise RuntimeError("Archiving in the project changed the team calendar")
    check_issues(ui, [])


def project_reader(ui, api, base, issues, today):
    # The owner's new task predates all other deadlines and is absent from the cached calendar.
    overdue = api(base + "/issues", title="Сверить сроки поставки", status="todo",
                  due_date=(today - timedelta(days=1)).isoformat())
    open_project(ui, 6)
    roles.absent(ui, "studio-new-page")
    check_issues(ui, [overdue, *issues[:4]], "project")
    ui.capture("25-project-viewer")
    ui.click("project-issue-0")
    ui.ready(f'id:task-view-title label:"{overdue["title"]}" within=task-editor')
    roles.absent(ui, "task-title", "task-save", "task-archive")
    ui.click("task-dismiss")
    if not ui.element("id:project-issue-0")["focused"]:
        raise RuntimeError("Reader lost focus after closing the project's card")
    if api("issues/" + overdue["id"]) != overdue:
        raise RuntimeError("Reader changed the overdue task")
    api("issues/" + overdue["id"] + "/archive", version=overdue["version"])
    ui.click("studio-refresh")
    ui.ready('id:project-count label:"Открытых задач · 5"')
    check_issues(ui, issues[:4], "project")


def project_links(ui, pages, issue):
    open_project(ui, 5)
    ui.click("project-tasks")
    ui.ready("id:tasks-refresh")
    ui.ready(issue_selector(issue, issue["assignee"]["display_name"]))
    open_studio(ui)
    open_project(ui, 5)
    ui.click("project-board")
    ui.ready("id:board-surface")
    ui.ready("id:board-refresh")
    open_studio(ui)
    open_project(ui, 5)
    # In the narrow layout, the full page list follows the tasks.
    ui.command("scroll id:project-issue-0 0 -640")
    ui.command("frame 3")
    for index, page in enumerate(pages):
        if button(ui, f"project-page-{index}") != page["title"]:
            raise RuntimeError("Expected all active pages in server order")
    roles.absent(ui, "project-page-4")
    ui.capture("26-project-pages")
    ui.click("project-page-2")
    ui.ready(f'id:note-title label:"{pages[2]["title"]}"')
    note(ui, [""], ids=["p"])
    if not ui.element(smoke.NOTE_INPUT)["focused"]:
        raise RuntimeError("Opening a project page must focus the editor")


def deny_creation(ui, api, base, member):
    open_studio(ui)
    title = "Не создавать после отзыва прав"
    draft(ui, title, member["display_name"])
    api(f"{base}/members/{member['id']}", method="PATCH", role="viewer")
    ui.click("task-save")
    ui.ready('id:task-error label:"Не удалось сохранить задачу. Недостаточно прав."')
    ui.ready("id:task-title", title)
    ui.capture("10-calendar-denied")
    ui.click("task-dismiss")
    ui.ready(roles.DENIED)
    ui.ready('id:note-title label:"Первая заметка коллеги"')
    open_studio(ui)
    ui.ready("id:studio-empty-issues")
    roles.absent(ui, "studio-new-task", "task-editor")
    if api(base + "/issues"):
        raise RuntimeError("Revoked writer created a task")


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
    project_links(ui, pages, issues[0])
    open_studio(ui)
    check_issues(ui, issues[:3])
    issue = issues[0]
    open_task(ui, issue)
    ui.capture("05-task")
    ui.click("task-dismiss")
    returned(ui, issues[:3])

    # Explicit navigation to Kanban must not bind its own editor to the Studio.
    ui.click("studio-tasks")
    ui.click_selector(issue_selector(issue, member["display_name"]))
    ui.ready("id:task-title within=task-editor", issue["title"])
    ui.click("task-dismiss")
    ui.ready("id:tasks-refresh")
    roles.absent(ui, "studio-refresh")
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
    # Opening a stale row must consult the server even before a manual refresh.
    open_task(ui, updated)
    ui.click("task-dismiss")
    returned(ui, issues[:3])
    ui.click("studio-refresh")
    check_issues(ui, issues[:3])

    open_widgets(ui)
    ui.click("studio-widget-load")
    close_widgets(ui)
    roles.absent(ui, "studio-load")
    ui.click("space-1")
    ui.ready('id:empty-create label:"Создать заметку"')
    open_studio(ui)
    ui.ready('id:studio-empty-issues label:"Открытых задач пока нет."')
    check_issues(ui, [])
    roles.absent(ui, "studio-page-0")
    check_cover(ui, "spectrum")
    check_long_heading(ui)
    ui.ready('id:studio-empty-load label:"Открытых задач пока нет."')
    ui.capture("06-empty")
    open_project(ui, 0, SECOND_SPACE)
    ui.ready('id:project-empty-issues label:"Нет открытых задач со сроком."')
    roles.absent(ui, "project-page-0", "project-issue-0")
    ui.ready("id:studio-new-page")
    check_cover(ui, "spectrum")
    ui.capture("27-project-empty")
    choose_cover(ui, "spectrum", "prism")
    ui.click("project-back")
    back_in_studio(ui)
    check_cover(ui, "prism")
    choose_cover(ui, "prism", "spectrum")
    open_project(ui, 0, SECOND_SPACE)
    ui.click("nav-studio")
    back_in_studio(ui)
    ui.click("space-0")
    note(ui, [""], ids=["p"])
    open_studio(ui)
    check_issues(ui, issues[:3])
    check_cover(ui, "prism")
    roles.absent(ui, "studio-load")
    open_widgets(ui)
    check_widgets(ui, {"load"}, "progress")
    ui.click("studio-widget-load")
    close_widgets(ui)
    ui.ready('id:studio-load label:"Загрузка"')
    if api(base + "/issues") != issues or api(base + "/pages") != pages:
        raise RuntimeError("Unexpected writes after the external update")
    created, day = create_tasks(ui, api, base, issues, member, today)
    edit_tasks(ui, api, base, issues, created, day)
    project_archive(ui, api, base, member, today, day)
    read_only(ui, api, base, member, updated, today)
    project_reader(ui, api, base, issues, today)

    api(f"{base}/members/{member['id']}", method="DELETE")
    ui.click("studio-refresh")
    ui.ready(roles.DENIED)
    ui.ready(f'id:space-0 label:"{SECOND_SPACE}"')
    ui.ready('id:empty-create label:"Создать заметку"')
    roles.absent(ui, "space-1", "page-0", "studio-issue-0", "studio-page-0", "editor", "task-editor",
                 "project-title", "project-count", "project-issue-0", "project-page-0", "project-back")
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
    deny_creation(ui, api, empty_base, member)
    choose_cover(ui, "spectrum", "silver")
    open_widgets(ui)
    for key in ("progress", "dates", "pages", "tasks"):
        ui.click("studio-widget-" + key)
    check_widgets(ui, set(WIDGETS) - {"load"}, "tasks")
    close_widgets(ui)
    check_empty_load(ui)
    ui.capture("22-widgets-viewer")


def check_empty_load(ui):
    ui.ready('id:studio-empty-load label:"Открытых задач пока нет."')
    roles.absent(ui, "studio-progress", "studio-new-task", "studio-scope", "studio-pages", "studio-tasks")


def check_restart(ui):
    ui.login()
    ui.ready(f'id:space-0 label:"{SECOND_SPACE}"')
    ui.ready('id:note-title label:"Первая заметка коллеги"')
    open_studio(ui)
    check_cover(ui, "silver")
    open_covers(ui, "silver")
    ui.command("key escape")
    check_cover(ui, "silver", focused=True)
    # The first PNG in a fresh process is decoded asynchronously.
    ui.command("wait 300")
    ui.capture("16-cover-restored")
    check_empty_load(ui)
    open_widgets(ui)
    check_widgets(ui, set(WIDGETS) - {"load"}, "progress")
    ui.capture("23-widgets-restored")
    close_widgets(ui)
    ui.logout()


def viewport(ui, size):
    ui.name = size  # Use the viewport in screenshot names, independently of the shared profile.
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
    # Both viewport runs and the reader's restart share this process deadline.
    with duo.pinned_client(timeout=240) as binary:
        screens = binary.parent.parent / "screens"
        print(f"Studio screenshots in {screens}", flush=True)
        if acceptance.sha256(binary) != binaries[identity.CLIENT]:
            raise RuntimeError("Pinned client differs from the signed test bundle")
        try:
            with smoke.isolated_server() as address:
                profile = previous_email = None
                for size in ("1240x800", "960x640"):
                    today = date.today()
                    email = "boris-" + size + "@example.test"
                    data = fixture(address, email, today)
                    with duo.window(binary, address, screens, "studio", email, smoke.PASSWORD,
                                    profile=profile) as ui:
                        viewport(ui, size)
                        if profile is not None:
                            ui.email = previous_email
                            check_restart(ui)
                            ui.email = email
                        exercise(ui, *data, today)
                        profile, previous_email = ui.profile, email
                    print(f"Passed {size}: scope, day, week, note, progress, board, task, refresh, empty space, "
                          "return, revocation, first new note, cancel, create for self and teammate, denied save, "
                          "fresh title, Kanban, Esc, rename, complete, archive, denied edit, viewer, covers, widgets, "
                          "project deadlines, pages, routes, focus, refresh and access loss",
                          flush=True)
                print("Passed: restored the reader's cover and widgets after restarting with the same profile", flush=True)
        finally:
            acceptance.check_database(url, sys.stdout.buffer)
        acceptance.check_binaries(binaries)
        identity.verify_pinned_client(binary)


if __name__ == "__main__":
    main()
