#!/usr/bin/env python3
"""Switch two independent servers in one desktop profile, then restart GPUI."""
import sys
import tempfile
import uuid
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
duo = import_module("native-duo")
smoke = duo.smoke


@contextmanager
def desktop(data, screens, password):
    with smoke.child(smoke.CLIENT, NERVEBOARD_DATA_DIR=data, NERVEBOARD_SERVER_URL="",
                     GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1280x800",
                     NO_PROXY="127.0.0.1", no_proxy="127.0.0.1") as proc:
        ui = duo.Window(proc, screens, "pilot", smoke.EMAIL, password)
        yield ui
        ui.command("quit")
        if proc.wait(timeout=4):
            raise RuntimeError("Desktop failed to quit")


def check_collapsed(ui):
    ui.ready('id:connection-settings label:"Настройки подключения"')
    if ui.command("find id:login-server")["count"]:
        raise RuntimeError("Server address visible on sign-in")


def select(ui, url, previous=None):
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


def write_note(ui, text, snapshot):
    ui.ready("id:undo")
    ui.ready(smoke.NOTE_INPUT, "")
    ui.append(text)
    ui.ready(smoke.NOTE_INPUT, text)
    for _ in range(50):
        saved = snapshot()
        if saved["update"]:
            return saved
        ui.command("wait 100")
    raise RuntimeError("Note was not saved")


def settings_logout(ui, url, role):
    ui.click("settings")
    ui.ready(f'id:profile-email label:"{ui.email}"')
    ui.ready(f'id:profile-role label:"{role}"')
    for action in ("settings-people", "settings-teams"):
        if bool(ui.command(f"find id:{action}")["count"]) != (role in ("Владелец", "Администратор")):
            raise RuntimeError(f"Unexpected {action} for {role}")
    ui.capture("profile-" + role)
    if role in ("Владелец", "Администратор"):
        ui.click("settings-teams")
        ui.ready("id:settings-new-team")
        ui.click("settings-close")
        ui.click("settings")
        ui.ready("id:profile-email")
    ui.click("settings-connection")
    ui.ready(f'id:settings-server label:"{url}"')
    ui.ready(f'id:connection-email label:"{ui.email}"')
    if ui.command("find id:connection-ok")["count"]:
        raise RuntimeError("Previous session check leaked into profile")
    ui.click("check-connection")
    ui.ready("id:connection-ok")
    ui.capture("connection")
    logout(ui, "settings-logout")


def logout(ui, button="logout"):
    # The server snapshot can precede the editor's acknowledgement.
    for _ in range(40):
        ui.click(button)
        ui.command("wait 150")
        if ui.command("find id:login-email")["count"]:
            ui.ready("id:login-email", "")
            ui.ready("id:auth-mode")
            return
    raise RuntimeError("Editor did not finish syncing")


def main():
    screens = Path("target/screens/server-switch") / uuid.uuid4().hex[:8]
    with smoke.isolated_server() as a, smoke.isolated_server() as b, tempfile.TemporaryDirectory() as data:
        first, second = f"http://{a}", f"http://{b}"
        password_a = smoke.PASSWORD
        api, space, page = smoke.seed_page(a)
        def snapshot_a():
            return api(f"pages/{page['id']}")

        accounts = {"member": "Участник", "admin": "Администратор", "viewer": "Читатель"}
        for role in accounts:
            email = f"{role}@example.test"
            api("auth/register", display_name=role, email=email, password=password_a)
            api(f"workspaces/{space['workspace_id']}/members", email=email, role=role)
        smoke.PASSWORD = uuid.uuid4().hex
        snapshot_b = smoke.seed(b)
        setting = Path(data) / "server-url"
        with desktop(data, screens, password_a) as ui:
            select(ui, first)
            ui.login()
            saved_a = write_note(ui, "Только А", snapshot_a)
            settings_logout(ui, first, "Владелец")
            for role, label in accounts.items():
                ui.email = f"{role}@example.test"
                ui.login()
                ui.ready("id:settings")
                ui.ready("id:nav-people")
                if ui.command("find id:editor")["count"]:
                    raise RuntimeError("Previous account's private editor remained open")
                settings_logout(ui, first, label)
            ui.email = smoke.EMAIL
            select(ui, second, first)
            ui.login()
            ui.ready('id:login-error label:"Проверьте почту и пароль или войдите заново."')
            if setting.read_text() != first or ui.command("find id:editor")["count"]:
                raise RuntimeError("Failed sign-in changed the profile or exposed an editor")
            ui.click("login-password")
            ui.command("key cmd-a")
            ui.command(f"type {smoke.PASSWORD}")
            ui.click("login-submit")
            saved_b = write_note(ui, "Только Б", snapshot_b)
            settings_logout(ui, second, "Владелец")
            if setting.read_text() != second or snapshot_a() != saved_a:
                raise RuntimeError("Server A changed or server B was not remembered")
        with desktop(data, screens, smoke.PASSWORD) as ui:
            check_collapsed(ui)
            ui.ready("id:login-email", "")
            ui.capture("login")
            ui.click("connection-settings")
            ui.ready("id:login-server", second)
            ui.capture("remembered")
            ui.click("connection-settings")
            check_collapsed(ui)
            ui.login()
            ui.ready(smoke.NOTE_INPUT, "Только Б")
            logout(ui)
            select(ui, first)
            ui.password = password_a
            ui.login()
            ui.ready(smoke.NOTE_INPUT, "Только А")
            if snapshot_a() != saved_a or snapshot_b() != saved_b:
                raise RuntimeError("Switching changed a note")
    print(f"Native server switch passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
