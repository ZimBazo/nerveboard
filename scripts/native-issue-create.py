#!/usr/bin/env python3
"""Create a task from a note selection and drop the first response after commit.

Use the native-tests build and local PostgreSQL described in native-smoke.py.
Run from the repository root.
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
from pathlib import Path

sys.dont_write_bytecode = True
duo = import_module("native-duo")
smoke = duo.smoke
TITLE = "Срок"
NOTE = f"{TITLE} и документы"


@contextmanager
def dropping_proxy(upstream, offline=None):
    attempts = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def forward(self):
            if self.headers.get("Upgrade", "").lower() == "websocket":
                return self.websocket()
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            headers = {key: val for key, val in self.headers.items() if key.lower() != "connection"}
            with closing(http.client.HTTPConnection(upstream, timeout=5)) as conn:
                conn.request(self.command, self.path, body, headers)
                response = conn.getresponse()
                data = response.read()
            drop = False
            if self.command == "PUT" and "/issue-requests/" in self.path:
                issue = json.loads(data)["id"] if response.status in (200, 201) else None
                attempts.append((self.path, response.status, issue))
                drop = len(attempts) == 1 and response.status == 201
            self.send_response(response.status)
            self.send_header("Content-Type", response.getheader("Content-Type", "application/json"))
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            # The mutation is committed. Close the response body before the client can decode it.
            self.wfile.write(data[:1] if drop else data)

        do_GET = do_POST = do_PUT = do_PATCH = forward

        def websocket(self):
            if offline is not None and offline.is_set():
                self.send_error(503)
                return
            host, port = upstream.split(":")
            with socket.create_connection((host, int(port)), timeout=5) as peer:
                headers = "".join(f"{name}: {value}\r\n" for name, value in self.headers.items())
                peer.sendall(f"GET {self.path} HTTP/1.1\r\n{headers}\r\n".encode())
                sockets = (self.connection, peer)
                while offline is None or not offline.is_set():
                    readable = select.select(sockets, [], [], 0.1)[0]
                    for source in readable:
                        data = source.recv(65536)
                        if not data:
                            return
                        (peer if source is self.connection else self.connection).sendall(data)

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"127.0.0.1:{server.server_port}", attempts
        finally:
            server.shutdown()
            thread.join()


def exercise(owner, viewer, api, space_id, attempts):
    owner.login()
    owner.ready("id:undo")
    owner.ready(smoke.NOTE_INPUT, "")
    owner.append(NOTE)
    owner.ready(smoke.NOTE_INPUT, NOTE)
    viewer.login()
    viewer.ready(smoke.NOTE_INPUT, NOTE)
    if viewer.command("find id:create-note-issue")["count"]:
        raise RuntimeError("A reader should not see the task creation action")

    owner.command("key cmd-left " + " ".join(["shift-right"] * len(TITLE)))
    owner.click("create-note-issue")
    owner.ready("id:create-note-issue label:\"Повторить создание\"")
    owner.ready(smoke.NOTE_INPUT, NOTE)
    issues_path = f"spaces/{space_id}/issues"
    [issue] = api(issues_path)
    if issue["title"] != TITLE or issue["status"] != "todo":
        raise RuntimeError(f"Expected a task named after the selection, got {issue}")
    owner.capture("01-response-lost")

    owner.click("create-note-issue")
    expected = f"{TITLE} [[issue:{issue['id']}]]{NOTE[len(TITLE):]}"
    owner.ready(smoke.NOTE_INPUT, expected)
    viewer.ready(smoke.NOTE_INPUT, expected)
    if api(issues_path) != [issue] or len(attempts) != 2:
        raise RuntimeError("The retry should leave exactly one task")
    path = f"/api/v1/spaces/{space_id}/issue-requests/"
    if (not attempts[0][0].startswith(path)
            or attempts != [(attempts[0][0], 201, issue["id"]), (attempts[0][0], 200, issue["id"])]):
        raise RuntimeError(f"The retry did not recover the original request: {attempts}")

    bounds = owner.element(smoke.NOTE_INPUT, expected)["bounds"]
    owner.capture("02-linked-note")
    owner.command(f"click {bounds['x'] + 74} {bounds['y'] + 14}")
    owner.ready("id:task-title within=task-editor", TITLE)
    owner.capture("03-task-card")
    print(f"Task {issue['key']} ({issue['id']}) survived a lost response without duplication")


def main():
    screens = Path("target/screens/issue-create") / uuid.uuid4().hex[:8]
    with duo.pinned_client() as binary, smoke.isolated_server() as address:
        api, space, _ = smoke.seed_page(address)
        email, password = "reader@example.test", uuid.uuid4().hex
        api("auth/register", display_name="Мария Соколова", email=email, password=password)
        api(f"workspaces/{space['workspace_id']}/members", email=email, role="viewer")
        api(f"spaces/{space['id']}/members", email=email, role="viewer")
        with dropping_proxy(address) as (proxy, attempts):
            with duo.window(binary, proxy, screens, "owner", smoke.EMAIL, smoke.PASSWORD) as owner, \
                 duo.window(binary, address, screens, "viewer", email, password) as viewer:
                exercise(owner, viewer, api, space["id"], attempts)
    print(f"Native issue creation passed, screenshots in {screens}")


if __name__ == "__main__":
    main()
