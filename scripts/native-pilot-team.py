#!/usr/bin/env python3
"""Check ordered fan-out for eight accounts on one isolated local server."""
import json
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from importlib import import_module

sys.dont_write_bytecode = True
from block_pushes import TEAM, check_applied, check_open, check_snapshot, generate, message

smoke = import_module("native-smoke")


def exercise(address, fixture):
    from websockets.sync.client import connect

    pushes = fixture["team"]["pushes"]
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
            check_open(ws, page, fixture["initial"])
            sockets.append(ws)

        with ThreadPoolExecutor(max_workers=TEAM) as pool:
            for start in range(0, len(pushes), TEAM):
                batch = pushes[start:start + TEAM]
                futures = [pool.submit(ws.send, message(push)) for ws, push in zip(sockets, batch)]
                for future in futures:
                    future.result(timeout=10)
                # The server chooses the order of concurrent writes. All clients must agree.
                for index, ws in enumerate(sockets):
                    expected = {push["change_id"]: push for push in batch}
                    seen = []
                    for revision in range(start + 1, start + TEAM + 1):
                        event = json.loads(ws.recv(timeout=10))
                        change = event.get("change_id") if isinstance(event, dict) else None
                        if not isinstance(change, str) or change not in expected:
                            raise RuntimeError(f"Unexpected or repeated change at revision {revision}")
                        check_applied(event, expected.pop(change), revision)
                        seen.append(change)
                    if index == 0:
                        reference = seen
                    elif seen != reference:
                        raise RuntimeError(f"Client {index} saw a different sequence")
        saved = api(f"pages/{page['id']}")
        check_snapshot(saved, page, len(pushes), fixture["team"]["snapshot"])
    print(f"{TEAM} accounts, {len(pushes)} edits, {TEAM * len(pushes)} ordered deliveries")


if __name__ == "__main__":
    fixture = generate("team")
    with smoke.isolated_server() as address:
        exercise(address, fixture)
