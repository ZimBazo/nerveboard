"""Exercise mod consent, launch, persistence and local data in a macOS test bundle."""
import shutil
import sqlite3
import sys
import tempfile
import uuid
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
launcher = import_module("native-bundle")
smoke = launcher.smoke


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


def seed_drafts(data, server, owner, page):
    # The client is closed. Create three recovery records in its disposable SQLite DB.
    with sqlite3.connect(Path(data) / "outbox.sqlite3") as db:
        for url, user in [(server, owner), (server + "/other", owner), (server, uuid.uuid4())]:
            draft = uuid.uuid4()
            path = Path(data) / "drafts" / str(user) / str(page) / f"{draft}.txt"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("test draft")
            seq = db.execute("INSERT INTO outbox(server,user_id,page_id,change_id,update_data) "
                             "VALUES (?,?,?,?,?)", (url, user.bytes, page.bytes, uuid.uuid4().bytes, b"test")).lastrowid
            db.execute("INSERT INTO outbox_recovery(seq,draft_id) VALUES (?,?)", (seq, draft.bytes))
    db.close()


def exercise(app, address, data, folder, screens):
    api, space, page = smoke.seed_page(address)
    api(f"spaces/{space['id']}/issues", title="Согласовать макет", status="in_progress")
    owner = uuid.UUID(api("me")["id"])
    package = folder / "unscheduled"
    shutil.copytree(smoke.ROOT / "crates/mods/examples/unscheduled", package)
    original = (package / "manifest.toml").read_text()
    disabled = folder / "disabled"
    disabled.mkdir()
    (disabled / "manifest.toml").write_text("enabled = false")
    with launcher.desktop(data, screens, app) as ui:
        launcher.switch.select(ui, f"http://{address}")
        ui.login()
        ui.ready("id:editor")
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
    seed_drafts(data, f"http://{address}", owner, uuid.UUID(page["id"]))
    with launcher.desktop(data, screens, app) as ui:
        ui.login()
        ui.ready("id:editor")
        settings(ui)
        ui.ready("id:mods-path", str(folder.resolve()))
        ui.ready("id:mod-disable-0")
        run(ui)
        settings(ui)
        ui.click("mod-disable-0")
        ui.ready("id:mod-enable-0")
        ui.click("settings-data")
        ui.ready('id:data-pending label:"0"')
        ui.ready('id:data-drafts label:"1"')
        ui.ready("id:draft-reveal-0")
        assert not ui.command("find id:draft-reveal-1")["count"]
        ui.capture("data")
    with launcher.desktop(data, screens, app) as ui:
        ui.login()
        ui.ready("id:editor")
        settings(ui)
        ui.ready("id:mod-enable-0")
        ui.click("settings-close")
        ui.click("nav-tools")
        ui.click("Моды")
        ui.ready("id:mods-reload")
        assert not ui.command("find id:mod-run-0")["count"]
        settings(ui)
        ui.click("mod-enable-0")
        ui.ready("id:mod-disable-0")
        assert (package / "manifest.toml").read_text() == original
        (package / "manifest.toml").write_text(original + "\n# upgrade\n")
        ui.click("mods-refresh")
        ui.ready("id:mod-enable-0")
        moved = folder.with_name("moved")
        folder.rename(moved)
        ui.click("mods-refresh")
        ui.ready("id:mods-refresh")
        assert not ui.command("find id:mod-enable-0")["count"]
        moved.rename(folder)
        ui.click("mods-refresh")
        ui.ready("id:mod-enable-0")


if __name__ == "__main__":
    screens = smoke.ROOT / "target/screens/mods" / uuid.uuid4().hex[:8]
    print(screens, flush=True)
    with launcher.bundle() as app, smoke.isolated_server() as address, tempfile.TemporaryDirectory() as root:
        exercise(app, address, str(Path(root) / "profile"), Path(root) / "sample mods", screens)
    print("Native mod settings and restart passed")
