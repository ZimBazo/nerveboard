#!/usr/bin/env python3
"""B9.3: move a block offline while a second Kit client edits it on the server.

Requires separately authorized windows, a pinned test app and an isolated test DB.
"""
import json
import os
import sys
import threading
from importlib import import_module

sys.dont_write_bytecode = True
bold = import_module("native-bold")
kinds, duo, smoke, recovery = bold.kinds, bold.duo, bold.smoke, bold.recovery


def exercise(owner, peer, offline, changes, page, users):
    for ui in (owner, peer):
        ui.login()
        kinds.observe(ui, [smoke.paragraph("")], empty_history=True)

    first = smoke.paragraph("План")
    owner.append(first["text"])
    owner.command("key enter")
    split = owner.note_blocks([first["text"], ""])
    second = dict(smoke.paragraph("Срок"), id=split["blocks"][1]["id"])
    owner.append(second["text"])
    original = [first, second]
    initial = dict(owner=kinds.observe(owner, original), peer=kinds.observe(peer, original))
    duo.assert_caret(initial["owner"], kinds.document_end(original))

    offline.set()
    try:
        disconnected = recovery.offline_blocks(owner, original, pending=0)
        owner.command("key alt-up")
        moved = [second, first]
        queued = recovery.offline_blocks(owner, moved, pending=1)

        peer.at_end()
        duo.assert_caret(kinds.observe(peer, original), kinds.document_end(original))
        peer.command('type "!"')
        edited = dict(second, text=second["text"] + "!")
        online = kinds.observe(peer, [first, edited])
        isolated = recovery.offline_blocks(owner, moved, pending=1)
        # Kit types one scalar per change. Only the peer's edit may follow the split and typing.
        authors = [users["owner"]] * (len(first["text"]) + 1 + len(second["text"]))
        authors.append(users["peer"])
        before = changes()
        bold.check_journal(before, page, authors)
        for ui in (owner, peer):
            ui.capture("01-offline")
    finally:
        offline.clear()

    recovery.wait_reconnected(owner)
    expected = [edited, first]
    final = dict(owner=kinds.observe(owner, expected), peer=kinds.observe(peer, expected))
    journal = changes()
    bold.check_journal(journal, page, authors + [users["owner"]])
    if journal[:-1] != before:
        raise RuntimeError("Reconnect changed previously acknowledged packets")
    for ui in (owner, peer):
        ui.capture("02-reconnected")
    return dict(page=page, initial=initial, disconnected=disconnected, queued=queued,
                offline=dict(owner=isolated, peer=online, revision=len(before)), final=final, journal=journal)


def main():
    if not os.environ.get("TEST_DATABASE_URL"):
        raise RuntimeError("Set TEST_DATABASE_URL for an owned, isolated PostgreSQL test instance")
    smoke.test_database_url()
    offline = threading.Event()
    with duo.pinned_client() as binary, smoke.isolated_server(with_changes=True) as (address, changes):
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        member, email, password = recovery.invite_peer(api, space)
        users = dict(owner=api("me")["id"], peer=member["id"])
        with recovery.proxy.dropping_proxy(address, offline) as (endpoint, _):
            with duo.window(binary, endpoint, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
                 duo.window(binary, address, screens, "peer", email, password) as peer:
                proof = exercise(owner, peer, offline, changes, page["id"], users)
        proof["disk"] = {ui.name: kinds.closed_disk(ui, server, users[ui.name], page["id"], "after-ack")
                         for ui, server in ((owner, endpoint), (peer, address))}
        saved = api(f"pages/{page['id']}")
        if (saved["page"] != dict(page, revision=len(proof["journal"])) or changes() != proof["journal"]
                or not recovery.valid_bytes(saved["update"], recovery.MAX_SNAPSHOT_BYTES)):
            raise RuntimeError("Unexpected server snapshot or changes after both client exits")
        proof["snapshot"] = saved
        (run / "recovery-move-proof.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native offline block move passed. Artifacts in {run}")


if __name__ == "__main__":
    main()
