#!/usr/bin/env python3
"""Create a task from a note selection and drop the first response after commit.

Code port only. Runtime requires separate authorization, an owned synthetic DB
and packaged isolated test identity. Artifacts stay in target/native-runs/<UUID>/.
"""

import http.client
import json
import select
import socket
import sys
import threading
import uuid
from contextlib import closing, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import import_module
from urllib.parse import urlsplit

sys.dont_write_bytecode = True
from native_task_observation import canonical_uuid, note
duo = import_module("native-duo")
smoke = duo.smoke
links = import_module("native-issue-link")
TITLE = "Срок"
NOTE = f"{TITLE} и документы"
# InsertTask adds exactly one U+FFFC, no textual UUID token or extra space.
LINKED = f"{TITLE}\ufffc{NOTE[len(TITLE):]}"


@contextmanager
def dropping_proxy(upstream, offline=None, *, relay=None, concurrent=None, hold_created=None):
    # Validate before creating a socket or forwarding any request.
    smoke.identity.local_url(f"http://{upstream}")
    endpoint = urlsplit(f"http://{upstream}")
    if endpoint.path:
        raise RuntimeError("Proxy upstream must be an explicit loopback authority, without a path")
    attempts = []
    failures = []
    put_lock = threading.Lock()
    join_handlers = relay is not None or concurrent is not None or hold_created is not None

    class Handler(BaseHTTPRequestHandler):
        timeout = 12 if join_handlers else None

        def log_message(self, *_):
            pass

        def forward(self):
            if self.headers.get("Upgrade", "").lower() == "websocket":
                return self.websocket()
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            headers = {key: val for key, val in self.headers.items() if key.lower() != "connection"}
            creating = self.command == "PUT" and "/issue-requests/" in self.path
            if creating and concurrent is not None:
                try:
                    with put_lock:
                        response, data = concurrent(upstream, self.path, body, headers)
                except Exception as error:
                    failures.append(error)
                    self.send_error(502)
                    return
            else:
                with closing(http.client.HTTPConnection(upstream, timeout=5)) as conn:
                    conn.request(self.command, self.path, body, headers)
                    response = conn.getresponse()
                    data = response.read()
            drop = False
            if creating:
                issue = json.loads(data)["id"] if response.status in (200, 201) else None
                drop = not any(attempt[0] == self.path for attempt in attempts) and response.status == 201
                attempts.append((self.path, response.status, issue, body))
                if drop and hold_created is not None:
                    # Keep even the headers from the original process until it exits.
                    try:
                        hold_created()
                    except Exception as error:
                        failures.append(error)
                    return
            self.send_response(response.status)
            self.send_header("Content-Type", response.getheader("Content-Type", "application/json"))
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            # The mutation is committed. Close the response body before the client can decode it.
            self.wfile.write(data[:1] if drop else data)

        do_GET = do_POST = do_PUT = do_PATCH = forward

        @contextmanager
        def upstream_socket(self):
            with socket.create_connection((endpoint.hostname, endpoint.port), timeout=5) as peer:
                headers = "".join(f"{name}: {value}\r\n" for name, value in self.headers.items())
                peer.sendall(f"GET {self.path} HTTP/1.1\r\n{headers}\r\n".encode())
                yield peer

        def websocket(self):
            if offline is not None and offline.is_set():
                self.send_error(503)
                return
            if relay is not None:
                # Count the subscription before connect/upgrade: a failed first
                # attempt must not be silently replaced by a reconnect.
                return relay(self, self.upstream_socket())
            with self.upstream_socket() as peer:
                sockets = (self.connection, peer)
                while offline is None or not offline.is_set():
                    readable = select.select(sockets, [], [], 0.1)[0]
                    for source in readable:
                        data = source.recv(65536)
                        if not data:
                            return
                        (peer if source is self.connection else self.connection).sendall(data)

    try:
        with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            if join_handlers:
                # Join the bounded handlers on close, including any unexpected reconnect.
                server.daemon_threads = False
            thread = threading.Thread(target=server.serve_forever)
            thread.start()
            try:
                yield f"127.0.0.1:{server.server_port}", attempts
            finally:
                server.shutdown()
                thread.join()
    finally:
        if failures:
            raise RuntimeError("Proxied task request failed") from failures[0]


def assert_retry(attempts, space_id, issue):
    canonical_uuid(issue["id"])
    prefix = f"/api/v1/spaces/{space_id}/issue-requests/"
    if len(attempts) != 2 or not attempts[0][0].startswith(prefix):
        raise RuntimeError("Expected exactly two attempts for the same task request")
    path, _, _, body = attempts[0]
    canonical_uuid(path.removeprefix(prefix))
    if attempts != [(path, 201, issue["id"], body), (path, 200, issue["id"], body)]:
        raise RuntimeError("Retry changed the request ID, body or canonical task UUID")
    fields = json.loads(body)
    if (fields.get("title") != issue["title"] or fields.get("status") != "todo"
            or any(fields.get(key) is not None for key in ("start_date", "due_date", "assignee_id"))):
        raise RuntimeError("Task request did not preserve the selected title/default fields")


def exercise(owner, viewer, api, space_id, attempts, *, observe=None):
    def synced(phase, text=NOTE, tasks=()):
        a = note(owner, [text], ids=["p"], tasks=tasks)
        b = note(viewer, [text], ids=["p"], tasks=tasks, writable=False)
        if observe is not None:
            observe(phase, a, b)

    owner.login()
    note(owner, [""], ids=["p"])
    owner.append(NOTE)
    note(owner, [NOTE], ids=["p"])
    viewer.login()
    note(viewer, [NOTE], ids=["p"], writable=False)
    if viewer.command("find id:create-note-issue")["count"]:
        raise RuntimeError("A reader should not see the task creation action")

    owner.at_start()
    owner.command("key " + " ".join(["shift-right"] * len(TITLE)))
    if observe is not None:
        synced("selected")
    owner.click("create-note-issue")
    owner.ready("id:create-note-issue label:\"Повторить создание\"")
    synced("lost")
    issues_path = f"spaces/{space_id}/issues"
    [issue] = api(issues_path)
    if issue["title"] != TITLE or issue["status"] != "todo":
        raise RuntimeError(f"Expected a task named after the selection, got {issue}")
    owner.capture("01-response-lost")

    owner.click("create-note-issue")
    markers = [("p", len(TITLE), issue["id"])]
    synced("linked", LINKED, markers)
    if api(issues_path) != [issue] or len(attempts) != 2:
        raise RuntimeError("The retry should leave exactly one task")
    assert_retry(attempts, space_id, issue)

    owner.capture("02-linked-note")
    links.follow_link(owner, issue["id"], "03-created")
    owner.ready("id:task-title within=task-editor", TITLE)
    owner.capture("03-task-card")
    owner.click("task-dismiss")
    owner.click("nav-notes")
    note(owner, [LINKED], ids=["p"], tasks=markers)
    # One embed is one history command; the preceding type burst was per scalar.
    owner.click("undo")
    synced("undone")
    if api(issues_path) != [issue]:
        raise RuntimeError("Undoing the embed deleted or changed the server issue")
    print(f"Task {issue['key']} ({issue['id']}) survived a lost response without duplication")
    return issue


def stale_source(owner, viewer, api, space_id, attempts, first):
    """Remove the visible source block via native selection/join before HTTP retry."""
    title = "Удалённый источник"
    owner.at_end()
    owner.command("key enter")
    state = owner.note_blocks([NOTE, ""])
    source = state["blocks"][1]["id"]
    owner.append(title)
    note(owner, [NOTE, title], ids=["p", source])
    note(viewer, [NOTE, title], ids=["p", source], writable=False)
    owner.at_end()
    owner.command("key home shift-end")
    owner.click("create-note-issue")
    owner.ready('id:create-note-issue label:"Повторить создание"')
    issues_path = f"spaces/{space_id}/issues"
    issues = api(issues_path)
    [issue] = [item for item in issues if item["id"] != first["id"]]
    if issue["title"] != title or len(issues) != 2 or first not in issues:
        raise RuntimeError("Stale-source creation changed the wrong task")

    # Cross-block replacement removes the right block from the visible order.
    # No model setter/Delete injection is used, nor any implicit recreation.
    owner.click_selector(smoke.NOTE_INPUT)
    owner.command("key cmd-a backspace")
    note(owner, [""], ids=["p"])
    note(viewer, [""], ids=["p"], writable=False)
    owner.click("create-note-issue")
    owner.ready('id:create-note-issue label:"Вставить ссылку"')
    owner.ready("id:open-created-issue")
    owner.ready("id:copy-created-issue")
    note(owner, [""], ids=["p"])
    note(viewer, [""], ids=["p"], writable=False)
    assert_retry(attempts[2:], space_id, issue)
    if api(issues_path) != issues or len(attempts) != 4:
        raise RuntimeError("Stale retry duplicated or changed a task")
    owner.capture("04-stale-source-not-recreated")

    owner.at_start()  # Explicit new target in the surviving paragraph.
    owner.click("create-note-issue")
    markers = [("p", 0, issue["id"])]
    note(owner, ["\ufffc"], ids=["p"], tasks=markers)
    note(viewer, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    owner.click("undo")
    note(owner, [""], ids=["p"])
    note(viewer, [""], ids=["p"], writable=False)
    if api(issues_path) != issues or len(attempts) != 4:
        raise RuntimeError("Explicit insert/undo changed the task or resent HTTP creation")
    owner.click("redo")
    note(owner, ["\ufffc"], ids=["p"], tasks=markers)
    note(viewer, ["\ufffc"], ids=["p"], tasks=markers, writable=False)
    links.follow_link(viewer, issue["id"], "05-reader-created")
    reader_card(viewer, title)
    viewer.click("task-dismiss")
    viewer.click("nav-notes")
    return issue


def reader_card(viewer, title):
    viewer.ready(f'id:task-view-title label:"{title}" within=task-editor')
    if (viewer.command("find role:button within=task-editor")["count"] != 1
            or viewer.command("find id:task-title")["count"]):
        raise RuntimeError("Reader acquired task write controls")


def open_after_restart(ui, issue, phase, *, writable):
    links.follow_link(ui, issue["id"], phase)
    if writable:
        ui.ready("id:task-title within=task-editor", issue["title"])
    else:
        reader_card(ui, issue["title"])
    ui.click("task-dismiss")


def main():
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        screens = binary.parent.parent / "screens"
        api, space, page = smoke.seed_page(address)
        email, password = "reader@example.test", uuid.uuid4().hex
        api("auth/register", display_name="Мария Соколова", email=email, password=password)
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="viewer")
        api(f"spaces/{space['id']}/members", email=email, role="viewer")
        with dropping_proxy(address) as (proxy, attempts):
            with duo.window(binary, proxy, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
                 duo.window(binary, address, screens, "viewer", email, password) as viewer:
                first = exercise(owner, viewer, api, space["id"], attempts)
                issue = stale_source(owner, viewer, api, space["id"], attempts, first)
                profiles = owner.profile, viewer.profile
            saved = api(f"pages/{page['id']}")
            issues = api(f"spaces/{space['id']}/issues")
            # Restart only completed operations; in-flight creation restart is B8.
            for name, endpoint, email, secret, profile, writable in (
                    ("owner", proxy, smoke.EMAIL, smoke.PASSWORD, profiles[0], True),
                    ("viewer", address, email, password, profiles[1], False)):
                with duo.window(binary, endpoint, screens, name, email, secret, profile=profile) as ui:
                    ui.login()
                    state = note(ui, ["\ufffc"], ids=["p"], tasks=[("p", 0, issue["id"])], writable=writable)
                    if state["can_undo"] or state["can_redo"]:
                        raise RuntimeError("Restart must reopen with empty history")
                    open_after_restart(ui, issue, "06-restart", writable=writable)
            if (api(f"pages/{page['id']}") != saved
                    or api(f"spaces/{space['id']}/issues") != issues or len(attempts) != 4):
                raise RuntimeError("Reader/restart navigation wrote data or repeated HTTP creation")
    print(f"Native issue creation passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
