"""Exercise mod consent, reports and the local v1 overview across three pinned launches."""
import hashlib
import shutil
import sqlite3
import sys
import uuid
from contextlib import closing
from importlib import import_module

sys.dont_write_bytecode = True
connection = import_module("native-server-switch")
duo, smoke = connection.duo, connection.smoke


def settings(ui):
    ui.click("settings")
    ui.click("settings-mods")
    ui.ready("id:mods-path")


def run(ui):
    ui.click("settings-close")
    ui.click("nav-tools")
    ui.click("Моды")
    ui.click("mod-run-0")
    ui.ready("id:mod-copy")


def seed_drafts(profile, server, owner, active):
    """After exit/reap only. Opaque settings fixtures, never opened by LiveNote."""
    profile = smoke.identity.profile_path(profile)
    smoke.identity.run_path(profile.parent)
    smoke.identity.local_url(server)
    scope = hashlib.sha256(f"{server}\n{owner}".encode()).hexdigest()
    path = profile / "notes-v1" / scope / "outbox.sqlite3"
    if profile.name != "client-mods" or path.resolve() != path or not path.is_file():
        raise RuntimeError("Expected the existing synthetic client-mods v1 database")
    for suffix in ("", "-wal", "-shm", "-journal"):
        file = path.with_name(path.name + suffix)
        if file.is_symlink() or file.exists() and (not file.is_file() or file.stat().st_nlink != 1):
            raise RuntimeError("Redirected SQLite fixture path")

    # Keep decoys in this same DB: a missing SQL filter on either axis must fail
    # the UI counts even when the client chose the correct hashed directory.
    records = [(server, owner, "Личный черновик"), (server + "/other", owner, "Другой сервер"),
               (server, uuid.uuid4(), "Другой пользователь")]
    with closing(sqlite3.connect(path.as_uri() + "?mode=rw", uri=True)) as db, db:
        db.execute("BEGIN IMMEDIATE")
        for table in ("outbox", "outbox_recovery", "outbox_local"):
            if db.execute(f"SELECT 1 FROM {table} LIMIT 1").fetchone():
                raise RuntimeError("Settings fixture requires an empty synthetic outbox")
        for url, user, draft in records:
            page = uuid.uuid4()  # No corresponding server page; the only live page stays empty.
            if page == active:
                raise RuntimeError("Cannot seed the active note")
            key = (url, user.bytes, page.bytes)
            seq = db.execute("INSERT INTO outbox(server,user_id,page_id,change_id,update_data) VALUES (?,?,?,?,?)",
                             (*key, uuid.uuid4().bytes, b"synthetic-held")).lastrowid
            db.execute("INSERT INTO outbox_recovery(seq) VALUES (?)", (seq,))
            db.execute("INSERT INTO outbox_local(server,user_id,page_id,version,snapshot,draft) VALUES (?,?,?,?,?,?)",
                       (*key, uuid.uuid4().bytes, b"synthetic-snapshot", draft))


def exercise(binary, address):
    server = smoke.identity.local_url(f"http://{address}")
    screens = binary.parent.parent / "screens"
    folder = binary.parent.parent / "sample mods"
    api, space, page = smoke.seed_page(address)
    page_path = f"pages/{page['id']}"
    initial = api(page_path)
    api(f"spaces/{space['id']}/issues", title="Согласовать макет", status="in_progress")
    owner = uuid.UUID(api("me")["id"])
    package = folder / "unscheduled"
    shutil.copytree(smoke.ROOT / "crates/mods/examples/unscheduled", package)
    original = (package / "manifest.toml").read_text()
    disabled = folder / "disabled"
    disabled.mkdir()
    (disabled / "manifest.toml").write_text("enabled = false")
    with duo.window(binary, address, screens, "mods", smoke.EMAIL, smoke.PASSWORD) as ui:
        profile = ui.profile
        connection.check_start(ui, server)
        ui.login()
        connection.opened_note(ui)
        settings(ui)
        ui.ready("id:mods-choose")
        ui.fill("mods-path", str(folder))
        ui.click("mods-apply")
        ui.ready('id:mod-permission-0 label:"Чтение задач текущей команды · issues.read"')
        ui.click("mod-enable-0")
        ui.ready("id:mod-disable-0")
        ui.capture("enabled")
        run(ui)
        ui.capture("report")
    connection.check_saved(profile, server)
    seed_drafts(profile, server, owner, uuid.UUID(page["id"]))
    with duo.window(binary, address, screens, "mods", smoke.EMAIL, smoke.PASSWORD, profile=profile) as ui:
        connection.check_start(ui, server)
        ui.login()
        connection.opened_note(ui)
        settings(ui)
        ui.ready("id:mods-path", str(folder.resolve()))
        ui.ready("id:mod-disable-0")
        run(ui)
        settings(ui)
        ui.click("mod-disable-0")
        ui.ready("id:mod-enable-0")
        ui.click("settings-data")
        ui.ready('id:data-pending label:"1"')
        ui.ready('id:data-drafts label:"1"')
        ui.ready('id:draft-reveal-0 label:"Скопировать черновик"')
        if ui.command("find id:draft-reveal-1")["count"]:
            raise RuntimeError("Another profile's draft leaked into the overview")
        ui.capture("data")
    connection.check_saved(profile, server)
    with duo.window(binary, address, screens, "mods", smoke.EMAIL, smoke.PASSWORD, profile=profile) as ui:
        connection.check_start(ui, server)
        ui.login()
        connection.opened_note(ui)
        settings(ui)
        ui.ready("id:mod-enable-0")
        ui.click("settings-close")
        ui.click("nav-tools")
        ui.click("Моды")
        ui.ready("id:mods-reload")
        if ui.command("find id:mod-run-0")["count"]:
            raise RuntimeError("Disabled mod is still runnable")
        settings(ui)
        ui.click("mod-enable-0")
        ui.ready("id:mod-disable-0")
        if (package / "manifest.toml").read_text() != original:
            raise RuntimeError("Consent changed the package manifest")
        (package / "manifest.toml").write_text(original + "\n# upgrade\n")
        ui.click("mods-refresh")
        ui.ready("id:mod-enable-0")
        moved = folder.with_name("moved")
        folder.rename(moved)
        try:
            ui.click("mods-refresh")
            ui.ready("id:mods-refresh")
            if ui.command("find id:mod-enable-0")["count"] or ui.command("find id:mod-disable-0")["count"]:
                raise RuntimeError("Missing package remained in the catalog")
        finally:
            moved.rename(folder)
        ui.click("mods-refresh")
        ui.ready("id:mod-enable-0")
        ui.capture("restored")
    if api(page_path) != initial:
        raise RuntimeError("Settings checks changed the live note")


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        exercise(binary, address)
    print(f"Native mod settings and restart passed; artifacts: {binary.parent.parent}")


if __name__ == "__main__":
    main()
