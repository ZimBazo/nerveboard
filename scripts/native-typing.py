#!/usr/bin/env python3
"""B6.4b regression: one unpaced native burst, HTTP/disk equality and fresh-profile reopen.

Requires explicit GUI/DB authorization and the isolated test bundle, like native-duo.
No Keychain, Launch Services, OS dialogs or external provider APIs.
"""
import hashlib
import json
import sqlite3
import sys
import uuid
from contextlib import closing
from importlib import import_module

sys.dont_write_bytecode = True
duo = import_module("native-duo")
smoke = duo.smoke


def disk_proof(profile, address, saved):
    profile = smoke.identity.profile_path(profile)
    paths = list((profile / "notes-v1").glob("*/outbox.sqlite3"))
    if len(paths) != 1 or paths[0].is_symlink():
        raise RuntimeError("Expected one owned v1 SQLite profile")
    path = paths[0].resolve(strict=True)
    if not path.is_relative_to(profile):
        raise RuntimeError("SQLite profile escaped its owned client")
    # All writers have exited/reaped. Do not create WAL/shm during observation;
    # immutable is safe only for a fully checkpointed, now quiescent main file.
    wal = path.with_name(path.name + "-wal")
    if wal.exists() and wal.stat().st_size:
        raise RuntimeError("Exited burst writer left a non-checkpointed WAL; cannot inspect immutable main file")
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
        rows = db.execute("SELECT server,page_id,snapshot,draft,user_id FROM outbox_local").fetchall()
        pending = db.execute("SELECT count(*) FROM outbox").fetchone()[0]
    if (pending or len(rows) != 1 or rows[0][0] != "http://" + address
            or str(uuid.UUID(bytes=rows[0][1])) != saved["page"]["id"] or rows[0][3] is not None
            or path.parent.name != hashlib.sha256((rows[0][0] + "\n" + str(uuid.UUID(bytes=rows[0][4]))).encode()).hexdigest()
            or rows[0][2] != bytes(saved["update"])):
        raise RuntimeError("Burst did not persist the exact acknowledged HTTP snapshot in its scoped SQLite profile")
    return dict(path=str(path), pending=pending, draft=None, snapshot_bytes=len(rows[0][2]),
                exact_http_bytes=True)


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        snapshot = smoke.seed(address)
        with duo.window(binary, address, run / "screens", "typing-probe", smoke.EMAIL, smoke.PASSWORD) as ui:
            ui.login()
            ui.note_blocks([""], ids=["p"])
            ui.capture("01-before-burst")
            ui.at_end()
            # Exactly the B6.4a failing input: one driver command, native callback per scalar.
            ui.command("type " + json.dumps(smoke.TEXT, ensure_ascii=False))
            state = ui.note_blocks([smoke.TEXT], ids=["p"])
            if state["selection"] != {"start": len(smoke.TEXT), "end": len(smoke.TEXT), "reversed": False}:
                raise RuntimeError("Burst caret does not follow the complete text")
            if ui.element("id:note-sync-status")["label"] != "Синхронизировано":
                raise RuntimeError("Acknowledged burst has an unexpected host sync status")
            ui.capture("02-after-burst")
            saved = snapshot()
            (run / "burst-http-snapshot.json").write_text(json.dumps(saved, indent=2) + "\n")
            if saved["page"]["revision"] != len(smoke.TEXT) or not saved["update"]:
                raise RuntimeError("Expected exactly one server revision per native scalar, without duplicates")
            profile = ui.profile
        # Writer exited/reaped before read-only inspection. No database/model injection.
        proof = disk_proof(profile, address, saved)
        # A new profile has no local snapshot to hide a partial server document.
        with duo.window(binary, address, run / "screens", "typing-reader", smoke.EMAIL, smoke.PASSWORD) as ui:
            ui.login()
            reopened = ui.note_blocks([smoke.TEXT], ids=["p"])
            if reopened["can_undo"] or reopened["can_redo"]:
                raise RuntimeError("Fresh-profile reopened history must be empty")
            ui.capture("03-fresh-profile-server-reopen")
        if snapshot() != saved:
            raise RuntimeError("Read-only reopen changed the acknowledged HTTP snapshot")
        (run / "typing-proof.json").write_text(json.dumps(
            dict(state=state, snapshot=saved, disk=proof, reopened=reopened), ensure_ascii=False, indent=2) + "\n")
    print(f"Native unpaced typing probe passed; artifacts: {run}")


if __name__ == "__main__":
    main()
