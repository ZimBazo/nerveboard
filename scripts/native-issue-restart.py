#!/usr/bin/env python3
"""B8.2: quit Kit before a committed task response, then retry in the same profile.

Requires two authorized hidden clients and an owned synthetic PostgreSQL instance.
"""
import hashlib
import json
import sys
import threading
import uuid
from importlib import import_module

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note
concurrent = import_module("native-issue-concurrent")
create, duo, smoke, links = concurrent.create, concurrent.duo, concurrent.smoke, concurrent.links
archive = import_module("native-archive")
recovery = import_module("native-recovery")
switch = import_module("native-server-switch")
TEXT = create.NOTE
OFFSET = len(create.TITLE)
REVISION = 2 * len(TEXT) + 1  # One Kit callback per scalar plus the split.


class WithheldReply:
    def __init__(self):
        self.committed = threading.Event()
        self.exited = threading.Event()

    def __call__(self):
        self.committed.set()
        if not self.exited.wait(15):
            raise RuntimeError("Owner did not exit while the first HTTP response was withheld")


def first_request(attempts, space, issue):
    prefix = f"/api/v1/spaces/{space}/issue-requests/"
    if len(attempts) != 1 or not attempts[0][0].startswith(prefix):
        raise RuntimeError("Expected exactly one creation before explicit retry")
    path, status, task, body = attempts[0]
    request = canonical_uuid(path.removeprefix(prefix))
    if (status != 201 or task != canonical_uuid(issue["id"]) or issue["space_id"] != space
            or issue["key"] != "ЗАП-1" or issue["version"] != 1 or issue.get("archived", False) is not False
            or issue["title"] != create.TITLE or issue["status"] != "todo"):
        raise RuntimeError("The original request did not create exactly the selected task")
    return request, body


def check_creation(rows, server, actor, page, request, body, source):
    if len(rows) != 1:
        raise RuntimeError("Expected one durable unfinished task creation")
    scope = (server, *(uuid.UUID(value).bytes for value in (actor, page["id"], page["space_id"], request)))
    if rows[0][:-1] != scope:
        raise RuntimeError("Task request saved under the wrong identity, note, space or ID")
    payload = json.loads(rows[0][-1])
    if payload != dict(input=json.loads(body), block_id=source, offset=OFFSET, revision=REVISION):
        raise RuntimeError("Saved task input, source block, offset or revision changed")
    return payload


def disk(ui, endpoint, actor, page, request, body, source, *, complete):
    profile = ui.profile
    path, server = recovery.database_path(profile, endpoint, actor, page["id"],
                                          writer_closed=ui.proc.returncode == 0)
    switch.check_saved(profile, server)
    phase = "final" if complete else "queued"
    with recovery.disk_connection(path, profile, profile.parent / f"disk-evidence-{profile.name}-{phase}") as db:
        rows = db.execute("SELECT server,user_id,page_id,space_id,request_id,payload "
                          "FROM outbox_issue_creation").fetchall()
        if db.execute("SELECT COUNT(*) FROM outbox").fetchone() != (0,):
            raise RuntimeError("Expected no queued note edits after synchronization")
    if complete:
        if rows:
            raise RuntimeError("Saved link left unfinished task creation on disk")
        return None
    return check_creation(rows, server, actor, page, request, body, source)


def observe(owner, viewer, ids, api, page, phase, issue=None):
    linked = phase in ("linked", "redone", "archived")
    tasks = [(ids[1], OFFSET, issue["id"])] if linked else []
    texts = [TEXT, create.LINKED if linked else TEXT]
    a = note(owner, texts, ids=ids, tasks=tasks)
    b = note(viewer, texts, ids=ids, tasks=tasks, writable=False)
    if (b["can_undo"] or b["can_redo"] or viewer.command("find id:create-note-issue")["count"]
            or (a["can_undo"], a["can_redo"]) != (phase not in ("restarted", "undone"), phase == "undone")):
        raise RuntimeError(f"Unexpected permissions or personal history during {phase}")
    if phase == "selected":
        start = len(TEXT) + 1
        if a["selection"] != dict(start=start, end=start + OFFSET, reversed=False):
            raise RuntimeError("Expected a selection in the second of two equal paragraphs")
    if phase == "restarted" and a["selection"] != dict(start=0, end=0, reversed=False):
        raise RuntimeError("The deliberate new caret must be in the first paragraph")
    delta = dict(selected=0, held=0, restarted=0, linked=1, undone=2, redone=3, archived=3)[phase]
    saved = api(f"pages/{page['id']}")
    issues = api(f"spaces/{page['space_id']}/issues?include_archived=true")
    if (not saved["update"] or saved["page"] != dict(page, revision=REVISION + delta)
            or issues != ([issue] if issue is not None else [])):
        raise RuntimeError(f"Unexpected revision, changed task or duplicate during {phase}")
    return dict(owner=a, viewer=b, snapshot=saved)


def archive_task(owner, viewer, api, base, issue):
    links.follow_link(owner, issue["id"], "08-active")
    owner.ready("id:task-title within=task-editor", issue["title"])
    owner.click("task-archive")
    owner.ready("id:tasks-refresh")
    archived = dict(issue, archived=True, version=issue["version"] + 1)
    if api(f"{base}/issues") or api(f"issues/{issue['id']}") != archived:
        raise RuntimeError("Expected the same task in the archive only")
    # Returning to Notes reloads task labels with each reader's current access.
    viewer.click("nav-board")
    viewer.ready("id:board-refresh")
    for ui in (owner, viewer):
        ui.click("nav-notes")
        ui.ready(f'role:button id:note-task-0 label:"{issue["key"]}  {issue["title"]} · В архиве"')
        links.follow_link(ui, issue["id"], "09-archived")
        archive.archived_card(ui, archived)
        ui.capture("10-archived-card")
        ui.click("task-dismiss")
        ui.click("nav-notes")
    return archived


def exercise(binary, endpoint, viewer, api, page, attempts, reply):
    run = binary.parent.parent
    screens = run / "screens"
    base = f"spaces/{page['space_id']}"
    actor = canonical_uuid(api("me")["id"])
    url = smoke.identity.local_url(f"http://{endpoint}")
    proof = {}
    try:
        with duo.window(binary, endpoint, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as first:
            switch.check_start(first, url)
            first.login()
            note(first, [""], ids=["p"])
            first.append(TEXT)
            first.command("key enter")
            source = first.note_blocks([TEXT, ""])["blocks"][1]["id"]
            ids = ["p", source]
            first.append(TEXT)
            viewer.login()
            first.at_end()
            first.command("key home" + " shift-right" * OFFSET)
            proof["selected"] = observe(first, viewer, ids, api, page, "selected")
            first.click("create-note-issue")
            if not reply.committed.wait(8):
                raise RuntimeError("Proxy did not withhold a committed reply")
            [issue] = api(f"{base}/issues?include_archived=true")
            request, body = first_request(attempts, page["space_id"], issue)
            proof["held"] = observe(first, viewer, ids, api, page, "held", issue)
            first.capture("01-response-held")
            busy = first.command('find id:create-note-issue label:"Создаём задачу…"')["elements"]
            if len(busy) != 1 or not busy[0]["disabled"] or not busy[0]["visible"]:
                raise RuntimeError("Creation must still be in flight when Kit quits")
    finally:
        # duo.window awaits this exact child's exit before the proxy releases the socket.
        reply.exited.set()

    proof.update(first_pid=first.proc.pid, first_exit=first.proc.returncode, actor=actor, issue=issue,
                 request_id=request, body_sha256=hashlib.sha256(body).hexdigest(),
                 queued=disk(first, endpoint, actor, page, request, body, source, complete=False))
    (run / "issue-before-restart.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    with duo.window(binary, endpoint, screens, "owner", smoke.EMAIL, smoke.PASSWORD,
                    profile=first.profile) as owner:
        switch.check_start(owner, url)
        owner.login()
        owner.ready('id:create-note-issue label:"Повторить создание"')
        owner.at_start()
        proof["restarted"] = observe(owner, viewer, ids, api, page, "restarted", issue)
        if not proof["selected"]["snapshot"] == proof["held"]["snapshot"] == proof["restarted"]["snapshot"]:
            raise RuntimeError("Closing or reopening wrote to the note before confirmation")
        owner.capture("02-retry-offered")
        owner.ready('id:create-note-issue label:"Повторить создание"')
        first_request(attempts, page["space_id"], issue)
        owner.command("click id:create-note-issue")
        proof["linked"] = observe(owner, viewer, ids, api, page, "linked", issue)
        create.assert_retry(attempts, page["space_id"], issue)
        owner.ready('id:create-note-issue label:"Создать задачу"')
        for ui in (owner, viewer):
            ui.ready(f'role:button id:note-task-0 label:"{issue["key"]}  {issue["title"]}"')
            ui.capture("03-linked")
        owner.click("undo")
        proof["undone"] = observe(owner, viewer, ids, api, page, "undone", issue)
        owner.capture("04-undone")
        owner.click("redo")
        proof["redone"] = observe(owner, viewer, ids, api, page, "redone", issue)
        owner.capture("05-redone")
        proof["card"] = concurrent.board_card(viewer, api, base, issue)
        archived = archive_task(owner, viewer, api, base, issue)
        proof["archived_issue"] = archived
        proof["archived"] = observe(owner, viewer, ids, api, page, "archived", archived)

    proof.update(second_pid=owner.proc.pid, second_exit=owner.proc.returncode,
                 remaining=disk(owner, endpoint, actor, page, request, body, source, complete=True))
    if (proof["archived"]["snapshot"] != proof["redone"]["snapshot"]
            or api(f"pages/{page['id']}") != proof["redone"]["snapshot"]
            or api(f"{base}/board") != [proof["card"]]
            or api(f"{base}/issues?include_archived=true") != [archived]):
        raise RuntimeError("Archiving or closing changed the note, board or unique task")
    return proof


def main():
    concurrent.database("B8.2")
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        run = binary.parent.parent
        api, space, page = smoke.seed_page(address)
        email, password = "reader@example.test", uuid.uuid4().hex
        api("auth/register", display_name="Мария Соколова", email=email, password=password)
        for scope in (f"workspaces/{space['workspace_id']}", f"spaces/{space['id']}"):
            api(f"{scope}/members", email=email, role="viewer")
        reply = WithheldReply()
        with create.dropping_proxy(address, hold_created=reply) as (proxy, attempts), \
                duo.window(binary, address, run / "screens", "viewer", email, password) as viewer:
            proof = exercise(binary, proxy, viewer, api, page, attempts, reply)
        create.assert_retry(attempts, space["id"], proof["issue"])
        (run / "issue-restart.json").write_text(json.dumps(proof, ensure_ascii=False) + "\n")
    print(f"Native task creation restart passed, artifacts in {run}")


if __name__ == "__main__":
    main()
