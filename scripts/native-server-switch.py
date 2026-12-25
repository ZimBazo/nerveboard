#!/usr/bin/env python3
"""Switch two independent servers in one desktop profile, then restart GPUI."""
import sys
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import note

duo = import_module("native-duo")
smoke = duo.smoke


def check_saved(profile, expected):
    # Evidence only: the isolated client must always start with an explicit URL.
    smoke.identity.local_url(expected)
    path = smoke.identity.profile_path(profile) / "server-url"
    if path.resolve() != path or not path.is_file() or path.stat().st_nlink != 1 or path.read_text() != expected:
        raise RuntimeError("Unexpected saved server in the synthetic profile")


def check_collapsed(ui):
    ui.ready('id:connection-settings label:"Настройки подключения"')
    if ui.command("find id:login-server")["count"]:
        raise RuntimeError("Server address visible on sign-in")


def check_start(ui, url, *, capture=False):
    check_collapsed(ui)
    ui.ready("id:login-email", "")
    if capture:
        ui.capture("login")
    ui.click("connection-settings")
    ui.ready("id:login-server", url)
    if capture:
        ui.capture("explicit-server-b")
    ui.click("connection-settings")
    check_collapsed(ui)


def select(ui, url, previous=None):
    smoke.identity.local_url(url)
    check_collapsed(ui)
    ui.click("connection-settings")
    if previous:
        ui.ready("id:login-server", previous)
    ui.click("login-server")
    ui.command("key cmd-a")
    ui.command(f"type {url}")
    ui.ready("id:login-server", url)
    ui.click("connection-settings")
    check_collapsed(ui)


def opened_note(ui, text=""):
    state = note(ui, [text], ids=["p"])
    if state["can_undo"] or state["can_redo"]:
        raise RuntimeError("A reopened note must start with empty history")


def write_note(ui, text, snapshot):
    opened_note(ui)
    initial = snapshot()
    ui.append(text)
    note(ui, [text], ids=["p"])
    saved = snapshot()
    if (initial["page"]["revision"] != 0 or not initial["update"]
            or saved["page"]["id"] != initial["page"]["id"] or saved["page"]["revision"] != len(text)
            or not saved["update"] or saved["update"] == initial["update"]):
        raise RuntimeError("Expected a new acknowledged snapshot for this server's note")
    return saved


def settings_logout(ui, url, role, *, folder=None):
    ui.click("settings")
    ui.ready(f'id:profile-email label:"{ui.email}"')
    ui.ready(f'id:profile-role label:"{role}"')
    for action in ("settings-people", "settings-teams"):
        if bool(ui.command(f"find id:{action}")["count"]) != (role in ("Владелец", "Администратор")):
            raise RuntimeError(f"Unexpected {action} for {role}")
    phase = role if folder is None else folder.name
    ui.capture("profile-" + phase)
    if role in ("Владелец", "Администратор"):
        ui.click("settings-teams")
        ui.ready("id:settings-new-team")
        ui.click("settings-close")
        ui.click("settings")
        ui.ready("id:profile-email")
    # Each account starts with no mod settings, even the same email on B.
    ui.click("settings-mods")
    ui.ready("id:mods-refresh")
    ui.ready("id:mods-path", "")
    if folder is not None:
        folder.mkdir()
        ui.fill("mods-path", str(folder))
        ui.click("mods-apply")
        # The typed path already matches while a busy catalog still blocks navigation.
        ui.ready("id:mods-refresh")
        ui.ready("id:mods-path", str(folder))
    ui.click("settings-connection")
    ui.ready(f'id:settings-server label:"{url}"')
    ui.ready(f'id:connection-email label:"{ui.email}"')
    if ui.command("find id:connection-ok")["count"]:
        raise RuntimeError("Previous session check leaked into profile")
    ui.click("check-connection")
    ui.ready("id:connection-ok")
    ui.capture("connection-" + phase)
    ui.click("settings-logout")
    ui.ready("id:login-email", "")
    ui.ready("id:auth-mode")


def check_reopened(ui, url, text, folder):
    ui.login()
    opened_note(ui, text)
    check_saved(ui.profile, url)
    ui.click("settings")
    ui.click("settings-mods")
    ui.ready("id:mods-refresh")
    ui.ready("id:mods-path", str(folder))
    ui.capture("reopened-" + folder.name)
    ui.click("settings-close")


def check_no_editor(ui):
    if ui.command("find id:editor")["count"] or ui.command("find id:block-note-surface")["count"]:
        raise RuntimeError("A private note was exposed outside its account")


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as a, smoke.isolated_server() as b:
        run = binary.parent.parent
        screens = run / "screens"
        first, second = (smoke.identity.local_url(f"http://{address}") for address in (a, b))
        if first == second:
            raise RuntimeError("Two distinct isolated servers required")
        password_a, password_b = smoke.PASSWORD, uuid.uuid4().hex
        api, space, page = smoke.seed_page(a)
        def snapshot_a():
            return api(f"pages/{page['id']}")

        accounts = {"member": "Участник", "admin": "Администратор", "viewer": "Читатель"}
        for role in accounts:
            email = f"{role}@example.test"
            api("auth/register", display_name=role, email=email, password=password_a)
            api(f"workspaces/{space['workspace_id']}/members", email=email, role=role)
        snapshot_b = smoke.seed(b, password=password_b)
        with duo.window(binary, a, screens, "pilot", smoke.EMAIL, password_a) as ui:
            profile = ui.profile
            check_start(ui, first)
            ui.login()
            saved_a = write_note(ui, "Только А", snapshot_a)
            check_saved(profile, first)
            settings_logout(ui, first, "Владелец", folder=run / "mods-a")
            for role, label in accounts.items():
                ui.email = f"{role}@example.test"
                ui.login()
                ui.ready("id:settings")
                ui.ready("id:nav-people")
                check_no_editor(ui)
                settings_logout(ui, first, label)
            ui.email = smoke.EMAIL
            ui.fill("login-password", password_a)
            select(ui, second, first)
            ui.fill("login-email", ui.email)
            ui.click("login-submit")
            ui.ready('id:login-error label:"Введите пароль."')
            ui.fill("login-password", password_a)
            ui.click("login-submit")
            ui.ready('id:login-error label:"Проверьте почту и пароль или войдите заново."')
            check_saved(profile, first)
            check_no_editor(ui)
            ui.password = password_b
            ui.click("login-password")
            ui.command("key cmd-a")
            ui.command(f"type {password_b}")
            ui.click("login-submit")
            saved_b = write_note(ui, "Только Б", snapshot_b)
            settings_logout(ui, second, "Владелец", folder=run / "mods-b")
            if snapshot_a() != saved_a or saved_a["page"]["id"] == saved_b["page"]["id"]:
                raise RuntimeError("Expected distinct notes and an unchanged server A")
        check_saved(profile, second)
        with duo.window(binary, b, screens, "pilot", smoke.EMAIL, password_b, profile=profile) as ui:
            check_start(ui, second, capture=True)
            check_reopened(ui, second, "Только Б", run / "mods-b")
            ui.logout()
            select(ui, first, second)
            ui.password = password_a
            check_reopened(ui, first, "Только А", run / "mods-a")
            if snapshot_a() != saved_a or snapshot_b() != saved_b:
                raise RuntimeError("Switching changed a note")
    print(f"Native server switch passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
