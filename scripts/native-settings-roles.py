"""Check workspace and team role boundaries with a second session changing grants."""
import http.client
import json
import sys
from importlib import import_module

sys.dont_write_bytecode = True
connection = import_module("native-server-switch")
duo, smoke = connection.duo, connection.smoke
EMAIL = "admin@example.test"
DENIED = 'id:shell-error label:"Недостаточно прав. Список команд и роли обновлены."'


def expect_denied(address, token, path, *, status=403, method="POST", **body):
    conn = http.client.HTTPConnection(address, timeout=5)
    try:
        conn.request(method, "/api/v1/" + path, json.dumps(body).encode(),
                     {"Content-Type": "application/json", "Authorization": f"Bearer {token}"})
        response = conn.getresponse()
        if response.status != status:
            raise RuntimeError(f"{method} {path}: expected {status}, got {response.status}")
    finally:
        conn.close()


def absent(ui, *ids):
    for name in ids:
        if ui.command(f"find id:{name}")["count"]:
            raise RuntimeError(f"Unexpected control: {name}")


def profile(ui, company, role, team, admin=False):
    ui.ready("id:logout")
    ui.click("settings")
    ui.ready(f'id:profile-email label:"{EMAIL}"')
    ui.ready(f'id:profile-company label:"{company}"')
    ui.ready(f'id:profile-role label:"{role}"')
    ui.ready(f'id:profile-team label:"{team}"')
    if admin:
        ui.ready("id:settings-people")
        ui.ready("id:settings-teams")
    else:
        absent(ui, "settings-people", "settings-teams", "workspace-team")


def switch(ui, index):
    ui.click("workspaces")
    ui.click(f"workspace-{index}")
    ui.ready("id:logout")


def exercise(ui, address, api, first):
    session = api("auth/register", display_name="Борис", email=EMAIL, password=smoke.PASSWORD)
    admin, token = session["user"]["id"], session["token"]
    guest = "guest@example.test"
    other = "other@example.test"
    outsider = "outsider@example.test"
    for email in (guest, other, outsider):
        api("auth/register", display_name=email.split("@")[0], email=email, password=smoke.PASSWORD)
    a = f"workspaces/{first['workspace_id']}"
    team = f"spaces/{first['id']}"
    api(f"{a}/members", email=EMAIL, role="member")
    api(f"{team}/members", email=EMAIL, role="admin")
    for email in (guest, other):
        api(f"{a}/members", email=email, role="member")
    sibling = api(f"{a}/spaces", name="Соседняя")
    api(f"spaces/{sibling['id']}/members", email=EMAIL, role="member")
    b = "workspaces/" + api("workspaces", name="Вторая")["id"]
    api(f"{b}/members", email=EMAIL, role="admin")
    target = api(f"{b}/members", email=guest, role="member")["user"]["id"]
    second = api(f"{b}/spaces", name="Дизайн")
    api(f"spaces/{second['id']}/members", email=EMAIL, role="member")

    # Team administration cannot create teams, grant admin, or enroll outsiders.
    expect_denied(address, token, f"{a}/spaces", name="Запрещено")
    expect_denied(address, token, f"{a}/members", email=outsider, role="member")
    expect_denied(address, token, f"{team}/members", email=outsider, role="member", status=404)
    expect_denied(address, token, f"{team}/members", email=other, role="admin")
    expect_denied(address, token, f"spaces/{sibling['id']}/members", email=other, role="member")
    expect_denied(address, token, f"spaces/{second['id']}/members", email=guest, role="member")
    expect_denied(address, token, f"{b}/members/{target}", method="PATCH", role="admin")

    server = f"http://{address}"
    connection.check_start(ui, server)
    ui.login()
    connection.opened_note(ui)
    connection.check_saved(ui.profile, server)
    profile(ui, "Студия", "Участник", "Запуск · Администратор")
    ui.capture("team")
    ui.click("settings-close")
    ui.click("team")
    ui.ready("id:member-submit")
    absent(ui, "admin")
    ui.fill("member-email", guest)
    ui.click("member-submit")
    ui.ready("id:member-email", "")
    if not any(m["user"]["email"] == guest for m in api(f"{team}/members")):
        raise RuntimeError("Team administrator could not add a company member")
    ui.click("close-dialog")
    ui.click("space-1")
    profile(ui, "Студия", "Участник", "Соседняя · Участник")
    absent(ui, "team")
    ui.click("settings-close")
    switch(ui, 1)
    profile(ui, "Вторая", "Администратор", "Дизайн · Участник", True)
    absent(ui, "team")
    ui.capture("company")
    ui.click("settings-teams")
    ui.click("settings-new-team")
    ui.fill("create-name", "Не создавать")
    api(f"{b}/members/{admin}", method="PATCH", role="member")
    ui.click("create-submit")
    ui.ready(DENIED)
    ui.ready("id:logout")
    if api(f"{b}/spaces") != [second]:
        raise RuntimeError("Revoked company administrator changed the team list")
    absent(ui, "create-name", "workspace-team")
    ui.capture("revoked")
    profile(ui, "Вторая", "Участник", "Дизайн · Участник")
    ui.click("settings-close")
    switch(ui, 0)
    connection.opened_note(ui)
    ui.ready("id:team")
    ui.click("team")
    ui.ready("id:member-submit")
    ui.fill("member-email", other)
    api(f"{team}/members/{admin}", method="PATCH", role="member")
    ui.click("member-submit")
    ui.ready(DENIED)
    ui.ready("id:logout")
    absent(ui, "member-email", "team")
    if any(m["user"]["email"] == other for m in api(f"{team}/members")):
        raise RuntimeError("Revoked team administrator added a member")
    profile(ui, "Студия", "Участник", "Запуск · Участник")
    ui.click("settings-close")
    api(f"{b}/members/{admin}", method="PATCH", role="admin")
    switch(ui, 1)
    profile(ui, "Вторая", "Администратор", "Дизайн · Участник", True)
    ui.click("settings-people")
    ui.click(f"people-actions-{target}")
    ui.click_selector('label:"Читатель"')
    ui.ready('label:"Изменить роль"')
    ui.capture("before-confirmation")
    api(f"{b}/members/{admin}", method="PATCH", role="member")
    ui.command('click label:"Изменить роль"')
    ui.ready(DENIED)
    if [m["role"] for m in api(f"{b}/members") if m["user"]["id"] == target] != ["member"]:
        raise RuntimeError("Revoked company administrator changed the target role")
    absent(ui, "workspace-team", f"people-actions-{target}")
    profile(ui, "Вторая", "Участник", "Дизайн · Участник")


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        screens = binary.parent.parent / "screens"
        smoke.identity.local_url(f"http://{address}")
        api, first, _ = smoke.seed_page(address)
        with duo.window(binary, address, screens, "admin", EMAIL, smoke.PASSWORD) as ui:
            exercise(ui, address, api, first)
    print(f"Native settings role checks passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
