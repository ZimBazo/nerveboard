"""Generate synthetic v1 pushes offline and check exact server deliveries."""
import json
import os
import subprocess
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TEAM = 8
ROUNDS = 10
MAX_UPDATE_BYTES = 256 * 1024
MAX_SNAPSHOT_BYTES = 4 * 1024 * 1024


def valid_bytes(data, limit):
    return (type(data) is list and 0 < len(data) <= limit
            and all(type(byte) is int and 0 <= byte <= 255 for byte in data))


def message(push):
    return json.dumps(push, separators=(",", ":"))


def validate_page(page, first_id, count):
    if (type(page) is not dict or set(page) != {"pushes", "snapshot"}
            or not valid_bytes(page["snapshot"], MAX_SNAPSHOT_BYTES)
            or type(page["pushes"]) is not list or len(page["pushes"]) != count):
        raise ValueError()
    updates = set()
    for index, push in enumerate(page["pushes"], first_id):
        if (type(push) is not dict or set(push) != {"type", "change_id", "update"}
                or push["type"] != "push" or push["change_id"] != str(uuid.UUID(int=index))
                or not valid_bytes(push["update"], MAX_UPDATE_BYTES)
                or len(message(push)) > 4 * MAX_UPDATE_BYTES + 1024):
            raise ValueError()
        updates.add(bytes(push["update"]))
    if len(updates) != count:
        raise ValueError()


def generate(mode, task_id=None):
    args = [mode]
    if mode == "deployment":
        try:
            task = uuid.UUID(task_id) if isinstance(task_id, str) else None
            if task is None or not task.int or str(task) != task_id:
                raise ValueError()
        except ValueError:
            raise RuntimeError("Expected a canonical non-nil task UUID") from None
        args.append(task_id)
    elif mode != "team" or task_id is not None:
        raise ValueError("Expected team or deployment <task UUID>")
    # Do not pass account, profile or database settings to Cargo.
    allowed = {"PATH", "HOME", "USER", "TMPDIR", "LANG", "SDKROOT", "DEVELOPER_DIR",
               "CARGO_HOME", "RUSTUP_HOME", "CARGO_TARGET_DIR", "CARGO_INCREMENTAL"}
    env = {k: v for k, v in os.environ.items() if k in allowed}
    raw = subprocess.check_output(
        ["cargo", "run", "--offline", "--locked", "-q", "-p", "nerveboard-e2e",
         "--example", "block_pushes", "--", *args],
        cwd=ROOT, env=env, stdin=subprocess.DEVNULL, timeout=300,
    )
    try:
        fixture = json.loads(raw)
        if (fixture["format"] != "block-pushes-v1"
                or not valid_bytes(fixture["initial"], MAX_SNAPSHOT_BYTES)):
            raise ValueError()
        if mode == "team":
            if set(fixture) != {"format", "initial", "team"}:
                raise ValueError()
            validate_page(fixture["team"], 1, TEAM * ROUNDS)
        else:
            if (set(fixture) != {"format", "initial", "task_id", "pilot", "restored"}
                    or fixture["task_id"] != task_id):
                raise ValueError()
            validate_page(fixture["pilot"], 81, 2)
            validate_page(fixture["restored"], 83, 1)
    except (KeyError, TypeError, ValueError):
        raise RuntimeError("Invalid block-pushes-v1 output from Rust") from None
    return fixture


def check_snapshot(snapshot, page, revision, update):
    if (snapshot != dict(page=dict(page, revision=revision), update=update)
            or type(snapshot["page"]["revision"]) is not int
            or not valid_bytes(snapshot["update"], MAX_SNAPSHOT_BYTES)):
        raise RuntimeError(f"Unexpected page snapshot at revision {revision}")


def check_open(ws, page, update, revision=0):
    event = json.loads(ws.recv(timeout=5))
    if (type(page["revision"]) is not int or page["revision"] != 0 or page.get("archived", False) is not False
            or type(event) is not dict or set(event) != {"type", "snapshot"} or event["type"] != "snapshot"):
        raise RuntimeError("Expected a snapshot for the new page")
    check_snapshot(event["snapshot"], page, revision, update)


def check_applied(event, push, revision):
    if (event != dict(push, type="applied", revision=revision)
            or type(event["revision"]) is not int or not valid_bytes(event["update"], MAX_UPDATE_BYTES)):
        raise RuntimeError(f"Unexpected applied message at revision {revision}")
