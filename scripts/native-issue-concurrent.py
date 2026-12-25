#!/usr/bin/env python3
"""B8.1: replay one native selection concurrently, lose the reply, then retry in Kit.

Requires separate permission for two pinned clients and an owned PostgreSQL test DB.
"""
import hashlib
import http.client
import json
import os
import select
import subprocess
import sys
import time
import uuid
from contextlib import closing, contextmanager
from functools import partial
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note
create = import_module("native-issue-create")
duo, smoke, links = create.duo, create.smoke, create.links


def database(scenario="B8.1"):
    if "TEST_DATABASE_URL" not in os.environ:
        raise RuntimeError(f"{scenario} requires an explicit TEST_DATABASE_URL")
    return smoke.test_database_url()


@contextmanager
def hold_request(space, actor, request, proof):
    # Match issues::create. Only waiters on this transaction's one advisory
    # lock count, even if other databases or other task requests are busy.
    key = ":".join(canonical_uuid(value) for value in (space, actor, request))
    env = {k: v for k, v in os.environ.items() if not k.startswith("PG")}
    with subprocess.Popen(["psql", "-XqwAt", "-v", "ON_ERROR_STOP=1", "-d", database()],
                          env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, text=True) as pg:
        deadline = time.monotonic() + 4

        def query(sql):
            pg.stdin.write(sql + "\n")
            pg.stdin.flush()
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([pg.stdout], [], [], remaining)[0]:
                raise RuntimeError("Timed out waiting for concurrent task requests")
            line = pg.stdout.readline()
            if not line:
                raise RuntimeError("PostgreSQL stopped observing concurrent task requests")
            return json.loads(line)

        try:
            if query("BEGIN; SET LOCAL statement_timeout = '3s'; "
                     "SET LOCAL idle_in_transaction_session_timeout = '5s'; "
                     f"SELECT 1 FROM pg_advisory_xact_lock(hashtextextended('issue-create:{key}', 0));") != 1:
                raise RuntimeError("Did not acquire the task request lock")
            yield
            while True:
                pids = query("SELECT coalesce(json_agg(w.pid ORDER BY w.pid), '[]') "
                             "FROM pg_locks h JOIN pg_locks w USING (locktype,database,classid,objid,objsubid) "
                             "WHERE h.pid = pg_backend_pid() AND h.granted AND h.locktype = 'advisory' "
                             "AND NOT w.granted AND w.mode = 'ExclusiveLock';")
                if len(pids) >= 2:
                    if (len(pids) != 2 or any(type(pid) is not int or pid <= 0 for pid in pids)
                            or pids[0] == pids[1]):
                        raise RuntimeError("Expected exactly two distinct blocked server transactions")
                    proof["backend_pids"] = pids
                    break
                time.sleep(0.02)
        finally:
            try:
                pg.communicate("ROLLBACK;\n", timeout=2)
            except subprocess.TimeoutExpired:
                pg.kill()
                pg.communicate()
                raise RuntimeError("Could not release task request lock in time") from None
        if pg.returncode:
            raise RuntimeError("PostgreSQL task request lock failed")


def forward_put(upstream, path, body, headers, *, space, actor, proof):
    prefix = f"/api/v1/spaces/{space}/issue-requests/"
    if not path.startswith(prefix):
        raise RuntimeError("Unexpected space or task request path")
    request = canonical_uuid(path.removeprefix(prefix))
    digest = hashlib.sha256(body).hexdigest()

    def received(conn):
        response = conn.getresponse()
        return response, response.read()

    with closing(http.client.HTTPConnection(upstream, timeout=5)) as first:
        if "request_id" in proof:
            if ("lost" not in proof or "retry_status" in proof
                    or request != proof["request_id"] or digest != proof["body_sha256"]):
                raise RuntimeError("Unexpected task retry or changed request ID/body")
            first.request("PUT", path, body, headers)
            response, data = received(first)
            if response.status != 200 or json.loads(data) != proof["issue"]:
                raise RuntimeError("UI retry did not return the original task")
            proof["retry_status"] = response.status
            return response, data

        proof.update(request_id=request, body_sha256=digest)
        with closing(http.client.HTTPConnection(upstream, timeout=5)) as second:
            with hold_request(space, actor, request, proof):
                first.request("PUT", path, body, headers)
                second.request("PUT", path, body, headers)
            results = [received(first), received(second)]
    statuses = [response.status for response, _ in results]
    if sorted(statuses) != [200, 201]:
        raise RuntimeError("Expected one created task and one replay")
    issue = json.loads(results[0][1])
    canonical_uuid(issue["id"])
    if (issue != json.loads(results[1][1]) or issue["space_id"] != space or issue["key"] != "ЗАП-1"):
        raise RuntimeError("Concurrent responses disagree on the task or allocated number")
    proof.update(statuses=statuses, issue=issue)
    # Either connection can win. The UI must lose the 201 after both commits.
    return results[statuses.index(201)]


def record(phase, owner, viewer, api, page, attempts, proof):
    delta = {"selected": 0, "lost": 0, "linked": 1, "undone": 2, "redone": 3, "reopened": 3}[phase]
    snapshot = api(f"pages/{page['id']}")
    if (snapshot["page"] != dict(page, revision=len(create.NOTE) + delta) or not snapshot["update"]
            or phase == "lost" and snapshot != proof["selected"]["snapshot"]
            or phase == "reopened" and snapshot != proof["redone"]["snapshot"]):
        raise RuntimeError(f"Unexpected page change during {phase}")
    if phase == "selected" and owner["selection"] != dict(start=0, end=len(create.TITLE), reversed=False):
        raise RuntimeError("Expected the original title selection")
    count = {"selected": 0, "lost": 1}.get(phase, 2)
    issues = api(f"spaces/{page['space_id']}/issues?include_archived=true")
    if len(attempts) != count or issues != ([proof["issue"]] if count else []):
        raise RuntimeError(f"Unexpected task or client request count during {phase}")
    if phase == "reopened" and any(ui["can_undo"] or ui["can_redo"] for ui in (owner, viewer)):
        raise RuntimeError("A reopened note must have empty history")
    proof[phase] = dict(owner=owner, viewer=viewer, snapshot=snapshot)


def linked_views(owner, viewer, issue):
    markers = [("p", len(create.TITLE), issue["id"])]
    return (note(owner, [create.LINKED], ids=["p"], tasks=markers),
            note(viewer, [create.LINKED], ids=["p"], tasks=markers, writable=False))


def board_card(viewer, api, base, issue):
    card = api(f"{base}/board", id=str(uuid.uuid4()), color=0x5145CD, width=2.5,
               kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": issue["id"]})
    if card["kind"]["issue_id"] != issue["id"] or api(f"{base}/board") != [card]:
        raise RuntimeError("Board must contain one reference to the task from the note")
    viewer.click("nav-board")
    viewer.ready("id:board-surface")
    viewer.ready("id:board-refresh")
    viewer.capture("06-board")
    links.click_card(viewer)
    create.reader_card(viewer, issue["title"])
    viewer.capture("07-board-card")
    viewer.click("task-dismiss")
    viewer.click("nav-notes")
    return card


def main():
    database()
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        screens = run / "screens"
        api, space, page = smoke.seed_page(address)
        email, password = "reader@example.test", uuid.uuid4().hex
        api("auth/register", display_name="Мария Соколова", email=email, password=password)
        base = f"spaces/{space['id']}"
        for scope in (f"workspaces/{space['workspace_id']}", base):
            api(f"{scope}/members", email=email, role="viewer")
        proof = {}
        handler = partial(forward_put, space=space["id"], actor=api("me")["id"], proof=proof)
        with create.dropping_proxy(address, concurrent=handler) as (proxy, attempts):
            def observe(phase, a, b):
                record(phase, a, b, api, page, attempts, proof)
                if phase == "linked":
                    viewer.capture("02-linked-note")

            with duo.window(binary, proxy, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
                 duo.window(binary, address, screens, "viewer", email, password) as viewer:
                issue = create.exercise(owner, viewer, api, space["id"], attempts, observe=observe)
                owner.capture("04-undo")
                owner.click("redo")
                observe("redone", *linked_views(owner, viewer, issue))
                owner.capture("05-redone")
                proof["card"] = board_card(viewer, api, base, issue)
                linked_views(owner, viewer, issue)
                profiles = owner.profile, viewer.profile

            with duo.window(binary, proxy, screens, "owner", smoke.EMAIL, smoke.PASSWORD, profile=profiles[0]) as owner, \
                 duo.window(binary, address, screens, "viewer", email, password, profile=profiles[1]) as viewer:
                owner.login()
                viewer.login()
                observe("reopened", *linked_views(owner, viewer, issue))
                for ui in (owner, viewer):
                    ui.capture("08-reopened")
                    create.open_after_restart(ui, issue, "09-restart", writable=ui is owner)
        create.assert_retry(attempts, space["id"], issue)
        if (api(f"pages/{page['id']}") != proof["redone"]["snapshot"]
                or api(f"{base}/issues?include_archived=true") != [issue]
                or api(f"{base}/board") != [proof["card"]]):
            raise RuntimeError("Restart changed the note, task or board")
        (run / "issue-concurrent.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native concurrent task creation passed, artifacts in {run}")


if __name__ == "__main__":
    main()
