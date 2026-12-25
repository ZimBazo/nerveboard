#!/usr/bin/env python3
"""Register/create blocks/relogin through native callbacks in an explicitly authorized test run.

Requires the isolated test bundle and owned synthetic DB described in native-smoke.py.
Never runs a product app or reads a saved server/profile as a fallback.
"""

import signal
import sys
from importlib import import_module

sys.dont_write_bytecode = True
smoke = import_module("native-smoke")


def exercise(client, screens):
    ui = smoke.Window(client, screens, "first-run", smoke.EMAIL, smoke.PASSWORD)
    ui.ready("id:auth-mode")
    ui.capture("01-login")
    ui.login(register_as="Алина Орлова")
    for i, (item, label, name) in enumerate([
        ("workspace", "Создать рабочую область", "Студия Контур"),
        ("space", "Создать пространство", "Дизайн"),
        ("note", "Создать заметку", "План запуска"),
    ]):
        selector = f'id:empty-create label:"{label}"'
        ui.element(selector)
        ui.capture(f"{2 + 2*i:02}-{item}-empty")
        ui.click_selector(selector)
        ui.fill("create-name", name)
        ui.capture(f"{3 + 2*i:02}-{item}-create")
        ui.click_selector("id:create-submit label:Создать")

    state = ui.note_blocks([""], ids=["p"])
    if state["can_undo"] or state["can_redo"] or state["blocks"][0]["tasks"]:
        raise RuntimeError("Fresh note unexpectedly has undo history")
    ui.capture("08-editor")
    ui.append(smoke.TEXT)
    ui.note_blocks([smoke.TEXT])
    ui.command("key enter")
    ui.note_blocks([smoke.TEXT, ""])
    ui.append("План 🙂")
    state = ui.note_blocks([smoke.TEXT, "План 🙂"])
    ids = [block["id"] for block in state["blocks"]]
    ui.capture("09-written")
    ui.logout()  # Only after acknowledged state, not an arbitrary repaint delay.
    ui.capture("10-logged-out")
    ui.login()
    state = ui.note_blocks([smoke.TEXT, "План 🙂"], ids=ids)
    if state["can_undo"] or state["can_redo"]:
        raise RuntimeError("Reopening must reset history, not block content/order")
    ui.capture("11-reopened")
    ui.command("quit")
    if client.wait(timeout=4) != 0:
        raise RuntimeError("Desktop exited with an error")


def abort(signum, frame):
    raise RuntimeError("60 second timeout" if signum == signal.SIGALRM else "Terminated")


def main():
    run = smoke.identity.create_run()
    binary = smoke.identity.pin_client(run)  # Validate before any server/DB work.
    data = smoke.identity.profile_path(run / "client-first-run")
    data.mkdir(exist_ok=False)
    signal.signal(signal.SIGALRM, abort)
    signal.signal(signal.SIGTERM, abort)
    signal.alarm(60)
    try:
        with smoke.isolated_server() as address:
            with smoke.child(binary, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=str(data),
                             GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1440x900") as client:
                exercise(client, run / "screens")
    finally:
        signal.alarm(0)
    print(f"Native first run passed; artifacts: {run}")


if __name__ == "__main__":
    main()
