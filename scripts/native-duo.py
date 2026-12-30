#!/usr/bin/env python3
"""Two isolated native clients: split/move, peer input, personal history and anchored caret.

Requires separately authorized GUI/DB runtime and a packaged isolated test identity.
Pins/profiles/screenshots remain in a fresh target/native-runs/<unique>/ namespace.
"""

import signal
import sys
import uuid
from contextlib import contextmanager
from importlib import import_module

sys.dont_write_bytecode = True
smoke = import_module("native-smoke")
Window = smoke.Window


@contextmanager
def window(binary, address, screens, name, email, password, *, profile=None, kill_on_exit=False,
           vault_mock=None):
    if vault_mock is not None and (name != "nervbot" or kill_on_exit):
        raise RuntimeError("Vault mock requires the dedicated NervBot client and graceful exit")
    run = smoke.identity.run_path(binary.parent.parent)
    data = smoke.identity.profile_path(profile if profile is not None else run / f"client-{name}")
    if data.parent != run or data.name != f"client-{name}":
        raise RuntimeError("Client profile must belong to this pinned run and client")
    if profile is None:
        data.mkdir(exist_ok=False)
    elif not data.is_dir():
        raise RuntimeError("Restart requires the explicit existing profile from this run")
    # Every start, including explicit restarts, supplies the current owned server URL.
    capabilities = {} if vault_mock is None else dict(mock=vault_mock, keychain=True)
    with smoke.child(binary, **capabilities, NERVEBOARD_SERVER_URL=f"http://{address}", NERVEBOARD_DATA_DIR=str(data),
                     GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="1280x800") as proc:
        ui = Window(proc, screens if vault_mock is None else None, name, email, password)
        ui.profile = data
        yield ui
        if kill_on_exit:
            # Crash only this pinned child, without a graceful quit or a writer flush.
            if proc.poll() is not None:
                raise RuntimeError(f"{name} exited before the requested crash")
            proc.kill()
            if proc.wait(timeout=4) != -signal.SIGKILL:
                raise RuntimeError(f"{name} did not exit by SIGKILL")
            return
        ui.command("quit")
        if proc.wait(timeout=4) != 0:
            raise RuntimeError(f"{name} exited with an error")


def exercise(a, b, snapshot):
    b.login(register_as="Борис Соколов")
    b.ready("id:empty-create")
    b.logout()
    a.login()
    b.login()
    initial = a.note_blocks([""], ids=["p"])
    if initial["can_undo"] or initial["can_redo"] or initial["blocks"][0]["tasks"]:
        raise RuntimeError("Fresh snapshot must not require enabled undo to be ready")
    original = initial["blocks"][0]["id"]
    b.ready("id:empty-create")
    b.capture("01-before-invite")
    a.click("team")
    a.ready("id:close-dialog")
    a.fill("member-email", b.email)
    a.click("member-submit")
    a.ready("id:member-email", "")
    a.capture("02-invited")
    a.click("close-dialog")
    b.click("refresh")
    b.note_blocks([""], ids=[original])
    b.capture("03-refreshed")

    revision = 0

    def synced(phase, expected, ids=None):
        nonlocal revision
        state = a.note_blocks(expected, ids=ids)
        order = [block["id"] for block in state["blocks"]]
        b.note_blocks(expected, ids=order)
        saved = snapshot()
        if not saved["update"] or saved["page"]["revision"] <= revision:
            raise RuntimeError(f"No new acknowledged server snapshot after {phase}")
        revision = saved["page"]["revision"]
        print(f"{phase}: both clients acknowledged revision {revision}, {len(order)} unique blocks")
        for ui in (a, b):
            ui.capture(phase)
        return order

    a.append("Встреча🙂План")
    synced("04-first", ["Встреча🙂План"], [original])
    a.at_start()
    a.command("key " + " ".join(["right"] * len("Встреча🙂")))
    assert_caret(a.note_blocks(["Встреча🙂План"]), 9)
    a.command("key enter")
    order = synced("05-split", ["Встреча🙂", "План"])
    if order[0] != original or len(order) != 2:
        raise RuntimeError("Split must retain the left block and create one unique right block")
    moved = order[::-1]
    a.command("key alt-up")
    synced("06-move", ["План", "Встреча🙂"], moved)
    b.at_start()
    b.command("key end")
    b.command('type "!"')  # One scalar/callback and therefore one peer undo step.
    synced("07-peer", ["План!", "Встреча🙂"], moved)
    # The owner's last local command is move; undo/redo must retain the peer's input.
    a.command("key cmd-z")
    synced("08-undo-move", ["Встреча🙂", "План!"], order)
    a.command("key cmd-shift-z")
    synced("09-redo-move", ["План!", "Встреча🙂"], moved)
    b.command("key cmd-z")
    synced("10-peer-undo", ["План", "Встреча🙂"], moved)
    b.command("key cmd-shift-z")
    synced("11-peer-redo", ["План!", "Встреча🙂"], moved)
    a.command("key cmd-z")
    final = ["Встреча🙂", "План!"]
    synced("12-restored-order", final, order)

    # Boundary join and its personal undo use the same real keyboard path.
    a.at_end()
    a.command("key home backspace")
    synced("13-join", ["Встреча🙂План!"], [original])
    a.command("key cmd-z")
    synced("14-undo-join", final, order)

    saved = snapshot()
    for ui in (a, b):
        ui.logout()
    for ui in (a, b):
        ui.login()
        state = ui.note_blocks(final, ids=order)
        if state["can_undo"] or state["can_redo"]:
            raise RuntimeError("Reopened history must be empty")
        ui.capture("15-reopened")
    if snapshot() != saved:
        raise RuntimeError("Server snapshot changed while reopening the note")

    # Anchored input, not the obsolete full-text caret-diff expectation: replace
    # only the first block, then insert at two independent peer positions.
    b.at_start()
    b.command("key shift-end")
    b.command('type "abCDxy"')
    b.note_blocks(["abCDxy", final[1]], ids=order)
    synced("16-caret-base", ["abCDxy", final[1]], order)
    a.at_start()
    a.command("key right right right")  # abC|Dxy, UTF-16 offset 3.
    assert_caret(a.note_blocks(["abCDxy", final[1]]), 3)
    b.at_start()
    b.command("key right")
    b.command('type "!"')
    synced("17-before-caret", ["a!bCDxy", final[1]], order)
    assert_caret(a.note_blocks(["a!bCDxy", final[1]]), 4)
    b.at_start()
    b.command("key end left")
    b.command('type "?"')
    synced("18-after-caret", ["a!bCDx?y", final[1]], order)
    assert_caret(a.note_blocks(["a!bCDx?y", final[1]]), 4)
    a.command("type Z")
    final = ["a!bCZDx?y", final[1]]
    synced("19-caret-input", final, order)
    return final, order


def assert_caret(state, offset):
    if state["selection"] != {"start": offset, "end": offset, "reversed": False}:
        raise RuntimeError("Remote insert did not preserve the anchored local caret")


@contextmanager
def pinned_client(*, timeout=90):
    def abort(signum, frame):
        raise RuntimeError(f"{timeout} second timeout" if signum == signal.SIGALRM else "Terminated")

    run = smoke.identity.create_run()
    binary = smoke.identity.pin_client(run)
    signal.signal(signal.SIGALRM, abort)
    signal.signal(signal.SIGTERM, abort)
    signal.alarm(timeout)
    try:
        yield binary
    finally:
        signal.alarm(0)


def main():
    with pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        screens = run / "screens"
        snapshot = smoke.seed(address)
        email, password = f"boris-{run.name}@example.test", uuid.uuid4().hex
        with window(binary, address, screens, "alina", smoke.EMAIL, smoke.PASSWORD) as owner, \
             window(binary, address, screens, "boris", email, password) as peer:
            final, order = exercise(owner, peer, snapshot)
            profiles = owner.profile, peer.profile
        # Both children have exited/reaped before their explicit profiles are reused.
        saved = snapshot()
        for name, account, secret, profile in (("alina", smoke.EMAIL, smoke.PASSWORD, profiles[0]),
                                                ("boris", email, password, profiles[1])):
            with window(binary, address, screens, name, account, secret, profile=profile) as ui:
                ui.login()
                state = ui.note_blocks(final, ids=order)
                if state["can_undo"] or state["can_redo"]:
                    raise RuntimeError("Restart must preserve blocks but not history")
                ui.capture("20-process-restart")
        if snapshot() != saved:
            raise RuntimeError("Process restart changed the server snapshot")
    print(f"Native duo passed; artifacts: {run}")


if __name__ == "__main__":
    main()
