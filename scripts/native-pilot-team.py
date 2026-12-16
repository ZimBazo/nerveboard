#!/usr/bin/env python3
"""Check ordered fan-out for eight accounts on one isolated local server."""
import json
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from importlib import import_module

from websockets.sync.client import connect

sys.dont_write_bytecode = True
smoke = import_module("native-smoke")
TEAM = 8
ROUNDS = 10


def exercise(address):
    api, space, page = smoke.seed_page(address)
    url = f"ws://{address}/api/v1/pages/{page['id']}/sync"
    tokens = [api("auth/login", email=smoke.EMAIL, password=smoke.PASSWORD)["token"]]
    for i in range(1, TEAM):
        email = f"member{i}@example.test"
        account = api("auth/register", display_name=f"Member {i}", email=email, password=uuid.uuid4().hex)
        for parent in (f"workspaces/{space['workspace_id']}", f"spaces/{space['id']}"):
            api(parent + "/members", email=email, role="member")
        tokens.append(account["token"])

    with ExitStack() as stack:
        sockets = []
        for token in tokens:
            ws = stack.enter_context(connect(url, proxy=None, close_timeout=2,
                                             additional_headers={"Authorization": f"Bearer {token}"}))
            if json.loads(ws.recv(timeout=5))["snapshot"]["page"]["revision"] != 0:
                raise RuntimeError("Expected a new page")
            sockets.append(ws)

        expected = {}
        reference = []
        with ThreadPoolExecutor(max_workers=TEAM) as pool:
            for turn in range(ROUNDS):
                futures = []
                for index, ws in enumerate(sockets):
                    # Independent Yjs V1 inserts into the common XmlText (0, 1).
                    client = turn * TEAM + index + 1
                    text = f"[{index}:{turn}]".encode()
                    update = [1, 1, client, 0, 4, 0, 0, 1, len(text), *text, 0]
                    change = str(uuid.uuid4())
                    expected[change] = update
                    message = json.dumps(dict(type="push", change_id=change, update=update))
                    futures.append(pool.submit(ws.send, message))
                for future in futures:
                    future.result(timeout=10)
                for index, ws in enumerate(sockets):
                    seen = [json.loads(ws.recv(timeout=10)) for _ in range(TEAM)]
                    if index == 0:
                        reference.extend(seen)
                    elif seen != reference[-TEAM:]:
                        raise RuntimeError(f"Client {index} saw a different sequence")
        for revision, event in enumerate(reference, start=1):
            if (event["type"] != "applied" or event["revision"] != revision
                    or expected.pop(event["change_id"]) != event["update"]):
                raise RuntimeError(f"Invalid edit at revision {revision}")
        saved = api(f"pages/{page['id']}")
        if expected or saved["page"]["revision"] != TEAM * ROUNDS:
            raise RuntimeError("Unexpected persisted revision")
    print(f"{TEAM} accounts, {len(reference)} edits, {TEAM * len(reference)} ordered deliveries")


if __name__ == "__main__":
    with smoke.isolated_server() as address:
        exercise(address)
