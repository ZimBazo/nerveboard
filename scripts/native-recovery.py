#!/usr/bin/env python3
"""Native v1 offline/reconnect/restart or an isolated oversized-undo scenario.

Runtime requires separate GUI/DB authorization and an isolated pinned test app.
Only --oversized-undo needs the Rust B6.6a artifact and websockets 15.
"""
import argparse
import hashlib
import json
import shutil
import sqlite3
import sys
import threading
import time
import uuid
from contextlib import closing, contextmanager
from importlib import import_module
from pathlib import Path

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note, task_markers
proxy = import_module("native-issue-create")
duo, smoke = proxy.duo, proxy.smoke
BASE = "Встреча🙂"
FINAL = "А" + BASE + "Б"
GAPS = ("Process restart here is acknowledged-only; ACK loss, refusal and resolution have separate scripts.",)
FIXTURE_FORMAT = "native-oversized-undo-v1"
FIXTURE_SHA256 = "790649c61caf4243cd4ac836ea0b0511e8f2bdd7bef741f1157309a72d0653e9"
OVERSIZED_WARNING = "UI-ввод не сохранён · черновик только в памяти"
MAX_UPDATE_BYTES = 256 * 1024
MAX_SNAPSHOT_BYTES = 4 * 1024 * 1024
MAX_WS_BYTES = 4 * MAX_UPDATE_BYTES + 1024
DEFAULT_OVERSIZED_FIXTURE = smoke.ROOT / "target/oversized-undo-v1.json"


def valid_bytes(data, limit):
    return (isinstance(data, list) and 0 < len(data) <= limit
            and all(type(byte) is int and 0 <= byte <= 255 for byte in data))


def push_message(push):
    return json.dumps(push, separators=(",", ":"))


def load_oversized_fixture(path):
    """Load the Rust-produced artifact; do not synthesize v1 bytes in Python."""
    path = Path(path)
    if (path.is_symlink() or not path.is_file() or path.stat().st_nlink != 1
            or not 0 < path.stat().st_size <= 8 * 1024 * 1024):
        raise RuntimeError("Expected a regular Rust fixture file of at most 8 MiB")
    raw = path.read_bytes()
    # Pin the entire Rust stdout, including LF, to bind both opaque packets to
    # their exact snapshot and projected text without implementing a Yjs codec.
    digest = hashlib.sha256(raw).hexdigest()
    if digest != FIXTURE_SHA256:
        raise RuntimeError("Invalid native-oversized-undo-v1 SHA-256; regenerate with the Rust example")
    try:
        fixture = json.loads(raw)
        if (not isinstance(fixture, dict) or set(fixture) != {"format", "seed_pushes", "snapshot", "blocks"}
                or fixture["format"] != FIXTURE_FORMAT or not valid_bytes(fixture["snapshot"], MAX_SNAPSHOT_BYTES)):
            raise ValueError()
        blocks = fixture["blocks"]
        if (type(blocks) is not list or len(blocks) != 1 or type(blocks[0]) is not dict
                or set(blocks[0]) != {"id", "text"} or blocks[0]["id"] != "p"
                or type(blocks[0]["text"]) is not str or not blocks[0]["text"].isascii()
                or len(blocks[0]["text"]) != MAX_UPDATE_BYTES + 1):
            raise ValueError()
        pushes = fixture["seed_pushes"]
        if type(pushes) is not list or len(pushes) != 2:
            raise ValueError()
        for index, push in enumerate(pushes, 1):
            if (not isinstance(push, dict) or set(push) != {"type", "change_id", "update"}
                    or push["type"] != "push" or push["change_id"] != str(uuid.UUID(int=index))
                    or not valid_bytes(push["update"], MAX_UPDATE_BYTES)
                    or len(push_message(push).encode()) > MAX_WS_BYTES):
                raise ValueError()
    except (KeyError, TypeError, ValueError):
        raise RuntimeError("Invalid native-oversized-undo-v1 fields or limits") from None
    return dict(fixture=fixture, sha256=digest, path=str(path.resolve()))


def seed_oversized_fixture(address, api, page, fixture):
    """Seed a fresh page through authenticated WS Pushes and wait for each Applied."""
    smoke.identity.local_url("http://" + address)
    if "/" in address:
        raise RuntimeError("Expected an isolated server authority")
    page_id = canonical_uuid(page["id"])
    initial = api(f"pages/{page_id}")
    if (type(page["revision"]) is not int or page["revision"] != 0 or page.get("archived", False) is not False
            or initial["page"] != page or type(initial["page"]["revision"]) is not int
            or not valid_bytes(initial["update"], MAX_SNAPSHOT_BYTES)):
        raise RuntimeError("Expected a fresh empty page before oversized fixture seeding")
    from websockets.sync.client import connect
    token = api("auth/login", email=smoke.EMAIL, password=smoke.PASSWORD)["token"]
    url = f"ws://{address}/api/v1/pages/{page_id}/sync"
    events = []
    with connect(url, proxy=None, open_timeout=8, close_timeout=2, max_size=MAX_WS_BYTES,
                 additional_headers={"Authorization": f"Bearer {token}"}) as ws:
        opened = json.loads(ws.recv(timeout=8))
        if (opened != dict(type="snapshot", snapshot=initial)
                or type(opened["snapshot"]["page"]["revision"]) is not int
                or not valid_bytes(opened["snapshot"]["update"], MAX_SNAPSHOT_BYTES)):
            raise RuntimeError("Fixture seed socket did not open on the fresh API snapshot")
        for revision, push in enumerate(fixture["seed_pushes"], 1):
            ws.send(push_message(push))
            applied = json.loads(ws.recv(timeout=8))
            if (applied != dict(push, type="applied", revision=revision) or type(applied["revision"]) is not int
                    or not valid_bytes(applied["update"], MAX_UPDATE_BYTES)):
                raise RuntimeError(f"Fixture Push {revision} did not receive its exact ordered ACK")
            events.append(applied)
    saved = api(f"pages/{page_id}")
    if (saved["page"] != dict(page, revision=2) or type(saved["page"]["revision"]) is not int
            or not valid_bytes(saved["update"], MAX_SNAPSHOT_BYTES) or saved["update"] != fixture["snapshot"]):
        raise RuntimeError("Seeded server snapshot/revision differs from the validated Rust fixture")
    return dict(initial=initial, saved=saved, acknowledgements=events)


def read_observation(ui):
    """Explicit readonly error-state reader; never relax the healthy task reader's gate.

    This reads the painted projection, not hidden model/history or draft bytes.
    Held/unsubmitted/error are evidence, not permission to continue normal input.
    """
    return smoke.parse_note_state(ui.element(smoke.NOTE_STATE))


def held_label(pending, held, durable):
    status = "на диске" if durable else "в памяти"
    return f"Не готов · Нет связи · очередь {pending} · удержано {held} · draft: {status}"


def held_observation(ui, texts, *, ids, tasks, pending, held, durable):
    """Assert a terminal held view and the separate host LiveNote draft status.

    `durable` here is a UI claim. Only disk_evidence after writer shutdown proves
    the exact durable draft/bytes. Never equate UI-only unsubmitted input with it.
    """
    state = read_observation(ui)
    details = ui.element("id:note-live-state")["label"]
    expected = held_label(pending, held, durable)
    if (not held or held > pending or state["ready"] or state["connected"] or state["writable"]
            or state["unsubmitted"] or not state["error"] or (state["pending"], state["held"]) != (pending, held)
            or [b["text"] for b in state["blocks"]] != list(texts)
            or [b["id"] for b in state["blocks"]] != list(ids)
            or task_markers(state) != list(tasks) or details != expected):
        raise RuntimeError("Expected held FIFO and separate LiveNote draft, not a synced/UI-only draft")
    return state


@contextmanager
def disk_connection(path, profile, wal_copy):
    """Never open an original nonempty WAL in immutable mode or create its SHM.

    After writer reap, a retained WAL is valid SQLite state, not evidence of lost
    content. An explicit fresh evidence directory may hold byte-identical DB/WAL
    copies. SQLite reads those mode=ro and may rebuild SHM *only in that copy*.
    No checkpoint, repair, or write connection touches the application profile.
    """
    wal = path.with_name(path.name + "-wal")
    if wal.is_symlink() or wal.exists() and (not wal.is_file() or wal.stat().st_nlink != 1):
        raise RuntimeError("Redirected WAL evidence")
    if not wal.exists() or not wal.stat().st_size:
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
            yield db
        return
    if wal_copy is None:
        raise RuntimeError("Writer left a non-checkpointed WAL; immutable evidence would omit data")
    run = smoke.identity.run_path(profile.parent)
    # Every exit can leave a different WAL in the same profile.
    destinations = {run / ("disk-evidence-" + profile.name + phase)
                    for phase in ("", "-before-ack", "-after-ack", "-queued", "-refused", "-reopened",
                                  "-discarded", "-final")}
    if wal_copy not in destinations or wal_copy.resolve() != wal_copy:
        raise RuntimeError("WAL copy requires an explicit fresh evidence directory in the same owned run")

    def source_hashes():
        files = sorted(path.parent.iterdir())
        if any(p.is_symlink() or not p.is_file() or p.stat().st_nlink != 1 for p in files):
            raise RuntimeError("Redirected or unexpected SQLite evidence files")
        return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in files}

    before = source_hashes()
    wal_copy.mkdir(mode=0o700, exist_ok=False)
    for source in (path, wal):
        destination = wal_copy / source.name
        shutil.copyfile(source, destination)
        destination.chmod(0o400)
        if hashlib.sha256(destination.read_bytes()).hexdigest() != before[source.name]:
            raise RuntimeError("SQLite evidence copy differs from the exited writer's bytes")
    try:
        with closing(sqlite3.connect((wal_copy / path.name).as_uri() + "?mode=ro", uri=True)) as db:
            yield db
    finally:
        after = source_hashes()
        (wal_copy / "source-hashes.json").write_text(json.dumps(dict(before=before, after=after), indent=2) + "\n")
        if before != after:
            raise RuntimeError("Readonly SQLite evidence changed the application profile")


def database_path(profile, address, user, page, *, writer_closed):
    """Validate the single-account profile before any read of the stopped writer's DB."""
    if writer_closed is not True:
        raise RuntimeError("Close and reap every profile writer before immutable SQLite observation")
    server = smoke.identity.local_url("http://" + address)
    canonical_uuid(user)
    canonical_uuid(page)
    profile = smoke.identity.profile_path(profile)
    scope = hashlib.sha256((server + "\n" + user).encode()).hexdigest()
    path = profile / "notes-v1" / scope / "outbox.sqlite3"
    if path.resolve() != path or not path.is_file() or path.stat().st_nlink != 1:
        raise RuntimeError("Missing or redirected owned v1 SQLite profile")
    if list((profile / "notes-v1").iterdir()) != [path.parent]:
        raise RuntimeError("Unexpected second scope in a single-account recovery profile")
    return path, server


def disk_evidence(profile, address, user, page, *, writer_closed, wal_copy=None):
    """Readonly SQLite evidence, only after the caller exited/reaped all writers.

    Outbox bytes stay opaque. The first *recorded rejection* marks the retained
    tail here; Python does not infer local codec/schema/limit validity or ACKs.
    """
    path, server = database_path(profile, address, user, page, writer_closed=writer_closed)
    with disk_connection(path, profile, wal_copy) as db:
        local = db.execute("SELECT server,user_id,page_id,version,snapshot,draft FROM outbox_local").fetchall()
        rows = db.execute("SELECT o.seq,o.server,o.user_id,o.page_id,o.change_id,o.update_data,r.seq IS NOT NULL "
                          "FROM outbox o LEFT JOIN outbox_recovery r ON r.seq=o.seq ORDER BY o.seq").fetchall()
        orphans = db.execute("SELECT r.seq FROM outbox_recovery r LEFT JOIN outbox o ON o.seq=r.seq "
                             "WHERE o.seq IS NULL").fetchall()
    def blob_id(value):
        if not isinstance(value, bytes) or len(value) != 16:
            raise RuntimeError("Expected SQLite BLOB UUID, not a legacy text ID")
        return str(uuid.UUID(bytes=value))
    # These single-note synthetic profiles must not hide an unexpected scope.
    if len(local) != 1 or orphans:
        raise RuntimeError("Expected one complete scoped local snapshot and no orphan rejection")
    origin, who, which, version, snapshot, draft = local[0]
    expected_scope = (server, user, page)
    if ((origin, blob_id(who), blob_id(which)) != expected_scope
            or not isinstance(snapshot, bytes) or not snapshot or draft is not None and not isinstance(draft, str)):
        raise RuntimeError("Wrong SQLite scope or missing snapshot/draft evidence")
    changes = []
    for seq, origin, who, which, change, update, rejected in rows:
        if ((origin, blob_id(who), blob_id(which)) != expected_scope or not isinstance(update, bytes) or not update):
            raise RuntimeError("Wrong queued scope or missing original packet bytes")
        changes.append(dict(seq=seq, id=blob_id(change), update=list(update), rejected=bool(rejected)))
    if len({c["id"] for c in changes}) != len(changes):
        raise RuntimeError("Duplicate queued change UUID")
    barrier = next((i for i, change in enumerate(changes) if change["rejected"]), len(changes))
    return dict(path=str(path), server=server, user=user, page=page, version=blob_id(version),
                snapshot=list(snapshot), draft=draft, changes=changes, recorded_held=changes[barrier:])


def assert_retained(before, after):
    """No archive/retire/retry: exact rejected AND dependent/independent FIFO tail."""
    if not before["recorded_held"] or before != after or before["draft"] is None:
        raise RuntimeError("Held restart lost/reordered/changed bytes, snapshot or durable draft")


def assert_undo_refusal(before, refused, restored, deleted, current):
    """UI witness only; model history/limit proof remains in the Rust sync tests.

    Surface masks can_undo while its warning is active. After explicit UI reset,
    both stacks and selection must be unchanged; oversized text must NOT appear.
    This does not create a large fixture or claim that mock states test sync.
    """
    if (not before["can_undo"] or not before["ready"] or not before["connected"] or not before["writable"]
            or before["unsubmitted"] or before["pending"] or before["held"] or before["error"] is not None
            or not refused["unsubmitted"] or refused["writable"]
            or refused["can_undo"] or refused["can_redo"]
            or any(refused[k] != before[k] for k in ("blocks", "selection", "pending", "held", "error", "ready", "connected"))
            or restored != before or deleted != current):
        raise RuntimeError("Oversized undo must refuse without changing document/history/selection/server")


def offline_view(ui, text, *, pending):
    return offline_blocks(ui, [smoke.paragraph(text)], pending=pending)


def offline_blocks(ui, blocks, *, pending):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        state = read_observation(ui)
        # Event::Offline carries the transport error while keeping ready=true.
        # A stopped/refused session instead closes ready and/or holds its tail.
        if (state["held"] or state["unsubmitted"] or not state["ready"]
                or state["connected"] and state["error"]):
            raise RuntimeError("Unexpected refusal while checking offline input")
        if (state["ready"] and state["writable"] and not state["connected"] and state["pending"] == pending
                and state["blocks"] == blocks):
            return state
        ui.command("wait 100")
    raise RuntimeError("Native editor did not reach exact offline view")


def wait_reconnected(ui):
    """Observe the expected transport transition before using the healthy reader.

    Offline error text persists until the reconnect snapshot. Do not feed that
    expected intermediate state to task.note, and never ignore a held/refused one.
    """
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        state = read_observation(ui)
        if state["held"] or state["unsubmitted"] or not state["ready"]:
            raise RuntimeError("Reconnect stopped or refused input; no automatic retry")
        if state["connected"]:
            if state["error"]:
                raise RuntimeError("Reconnected editor still reports an error")
            return state
        ui.command("wait 100")
    raise RuntimeError("Native editor did not reconnect")


def oversized_undo(a, b, snapshot, large_texts, *, ids, seeded):
    """Run native deletion/peer input/undo/reset against validated Rust fixture data."""
    if ids != ["p"] or len(large_texts) != 1 or len(large_texts[0].encode()) != MAX_UPDATE_BYTES + 1:
        raise RuntimeError("Large-undo probe requires an explicitly validated large v1 fixture")
    for ui in (a, b):
        opened = note(ui, large_texts, ids=ids)
        if opened["can_undo"] or opened["can_redo"]:
            raise RuntimeError("Fixture seeding must not enter the editors' personal histories")
    if snapshot() != seeded:
        raise RuntimeError("Opening the editors changed the seeded snapshot")
    # Aim at the first line, clear of the block handle on its left. The
    # selector's vertical center is far below the window for this paragraph.
    bounds = a.element(smoke.NOTE_INPUT)["bounds"]
    a.command(f"click {bounds['x'] + bounds['width'] / 2} {bounds['y'] + 12}")
    if a.element(smoke.NOTE_INPUT)["focused"] is not True:
        raise RuntimeError("First-line click did not focus the oversized note")
    a.command("key cmd-a backspace")
    for ui in (a, b):
        note(ui, [""], ids=ids)
    deleted = snapshot()
    if deleted["page"] != dict(seeded["page"], revision=3) or deleted["update"] == seeded["update"]:
        raise RuntimeError("Native deletion did not commit exactly once")
    b.at_end()
    b.command('type "!"')
    peer = note(b, ["!"], ids=ids)
    before = note(a, ["!"], ids=ids)
    saved = snapshot()
    if (saved["page"] != dict(seeded["page"], revision=4) or saved["update"] == deleted["update"]
            or not before["can_undo"] or before["can_redo"] or not peer["can_undo"] or peer["can_redo"]):
        raise RuntimeError("Expected one committed peer edit and independent undo histories")
    a.command("key cmd-z")
    # The red message is plain text. The host exposes the warning via this
    # accessible status, while the surface exposes both draft controls.
    copy = a.element("id:copy-block-draft")
    reset = a.element("id:reset-block-draft")
    warning = a.element("id:note-sync-status")["label"]
    if (warning != OVERSIZED_WARNING or copy.get("label") != "Скопировать UI-черновик"
            or reset.get("label") != "Вернуться к заметке"):
        raise RuntimeError("Expected the Russian copy-draft and return-to-note warning controls")
    refused = read_observation(a)
    # Check the refusal before dismissing its warning: a wrong restored large
    # projection must fail here, not be hidden by resetting/reopening the editor.
    assert_undo_refusal(before, refused, before, saved, snapshot())
    if read_observation(b) != peer:
        raise RuntimeError("Refused undo changed the peer before reset")
    a.capture("01-oversized-undo-refused")
    a.click("reset-block-draft")  # Discards only the UI warning, never held FIFO.
    restored = note(a, ["!"], ids=ids)
    if a.element("id:note-sync-status")["label"] != "Синхронизировано" or note(b, ["!"], ids=ids) != peer:
        raise RuntimeError("Reset did not restore the synced status or changed the peer")
    final = snapshot()
    assert_undo_refusal(before, refused, restored, saved, final)
    a.capture("02-oversized-undo-reset")
    return dict(deleted=deleted, before=before, warning=warning, refused=refused, restored=restored,
                peer=peer, server_before=saved, server_after=final)


def invite_peer(api, space):
    email, password = "peer@example.test", uuid.uuid4().hex
    peer = api("auth/register", display_name="Борис", email=email, password=password)["user"]
    for base in (f"workspaces/{space['workspace_id']}", f"spaces/{space['id']}"):
        api(f"{base}/members", email=email, role="member")
    return peer, email, password


def oversized_main(fixture_path):
    loaded = load_oversized_fixture(fixture_path)
    fixture = loaded["fixture"]
    blocks = fixture["blocks"]
    ids = [block["id"] for block in blocks]
    texts = [block["text"] for block in blocks]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        owner_id = api("me")["id"]
        peer, email, password = invite_peer(api, space)
        seeded = seed_oversized_fixture(address, api, page, fixture)

        def snapshot():
            value = api(f"pages/{page['id']}")
            if type(value["page"]["revision"]) is not int or not valid_bytes(value["update"], MAX_SNAPSHOT_BYTES):
                raise RuntimeError("Invalid page revision or snapshot bytes")
            return value

        with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as a, \
             duo.window(binary, address, screens, "peer", email, password) as b:
            a.login()
            b.login()
            witness = oversized_undo(a, b, snapshot, texts, ids=ids, seeded=seeded["saved"])
        evidence = []
        for ui, user in ((a, owner_id), (b, peer["id"])):
            disk = disk_evidence(ui.profile, address, user, page["id"], writer_closed=True,
                                 wal_copy=run / ("disk-evidence-" + ui.profile.name))
            if disk["changes"] or disk["recorded_held"] or disk["draft"] is not None:
                raise RuntimeError("Refused undo left an unexpected SQLite queue or draft")
            evidence.append(disk)
        if snapshot() != witness["server_after"]:
            raise RuntimeError("Server changed after the two editors closed")
        proof = dict(fixture=dict(path=loaded["path"], sha256=loaded["sha256"], format=fixture["format"]),
                     page=page["id"], seeded=seeded, witness=witness, disk=evidence)
        (run / "oversized-undo-proof.json").write_text(json.dumps(proof, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"Oversized-undo native scenario completed; artifacts: {run}")


def main(argv=()):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--oversized-undo", action="store_true",
                        help="seed and run the Rust B6.6a fixture against two native editor windows")
    parser.add_argument("--fixture", type=Path,
                        help="Rust JSON fixture path (default: target/oversized-undo-v1.json)")
    args = parser.parse_args(argv)
    if args.oversized_undo:
        oversized_main(args.fixture or DEFAULT_OVERSIZED_FIXTURE)
    elif args.fixture is not None:
        parser.error("--fixture requires --oversized-undo")
    else:
        main_recovery()


def reconnect(a, b, offline, snapshot):
    for ui in (a, b):
        ui.login()
        note(ui, [""], ids=["p"])
    a.append(BASE)  # One unpaced driver burst, per-scalar native history/revisions.
    note(b, [BASE], ids=["p"])
    offline.set()
    try:
        offline_view(b, BASE, pending=0)
        b.at_end()
        b.command('type "Б"')
        offline_view(b, BASE + "Б", pending=1)
        a.at_start()
        a.command('type "А"')
        note(a, ["А" + BASE], ids=["p"])
        if snapshot()["page"]["revision"] != len(BASE) + 1:
            raise RuntimeError("Online native scalars were not committed exactly once")
        offline_view(b, BASE + "Б", pending=1)
        b.capture("01-offline")
    finally:
        offline.clear()
    wait_reconnected(b)
    for ui in (a, b):
        note(ui, [FINAL], ids=["p"])
    if snapshot()["page"]["revision"] != len(BASE) + 2:
        raise RuntimeError("Reconnect duplicated or lost an accepted packet")
    # Reconnect keeps the same session history, unlike process restart.
    b.command("key cmd-z")
    for ui in (a, b):
        note(ui, ["А" + BASE], ids=["p"])
    b.command("key cmd-shift-z")
    for ui in (a, b):
        note(ui, [FINAL], ids=["p"])
        ui.capture("02-reconnected")
    saved = snapshot()
    if saved["page"]["revision"] != len(BASE) + 4:
        raise RuntimeError("Undo/redo after reconnect did not commit exactly once")
    return saved


def main_recovery():
    offline = threading.Event()
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        owner_id = api("me")["id"]
        peer, email, password = invite_peer(api, space)
        def snapshot():
            return api(f"pages/{page['id']}")
        with proxy.dropping_proxy(address, offline) as (endpoint, _):
            with duo.window(binary, address, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as a, \
                 duo.window(binary, endpoint, screens, "peer", email, password) as b:
                saved = reconnect(a, b, offline, snapshot)
                profiles = a.profile, b.profile
            # Contexts have quit/waited/reaped both writers before readonly disk evidence.
            evidence = [disk_evidence(profiles[0], address, owner_id, page["id"], writer_closed=True,
                                      wal_copy=run / "disk-evidence-client-owner"),
                        disk_evidence(profiles[1], endpoint, peer["id"], page["id"], writer_closed=True,
                                      wal_copy=run / "disk-evidence-client-peer")]
            for disk in evidence:
                if disk["changes"] or disk["draft"] is not None:
                    raise RuntimeError("Acknowledged reconnect left pending packets or a durable draft")
            for name, server, account, secret, profile in (
                    ("owner", address, smoke.EMAIL, smoke.PASSWORD, profiles[0]),
                    ("peer", endpoint, email, password, profiles[1])):
                with duo.window(binary, server, screens, name, account, secret, profile=profile) as ui:
                    ui.login()
                    state = note(ui, [FINAL], ids=["p"])
                    if state["can_undo"] or state["can_redo"]:
                        raise RuntimeError("Restart must reset history, not note identity/content")
                    ui.capture("03-restart")
            if snapshot() != saved:
                raise RuntimeError("Restart replayed or changed the acknowledged snapshot")
            (run / "recovery-proof.json").write_text(json.dumps(
                dict(snapshot=saved, disk=evidence, remaining=GAPS), ensure_ascii=False, indent=2) + "\n")
    print(f"Native offline/reconnect/restart passed; artifacts: {run}")
    print("Scope: " + " ".join(GAPS))


if __name__ == "__main__":
    main(sys.argv[1:])
