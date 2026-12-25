"""Local Docker rehearsal with disposable PostgreSQL 18, Nginx and two server images."""

import http.client
import json
import ssl
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import ExitStack, contextmanager
from pathlib import Path

from block_pushes import check_applied, check_open, check_snapshot, generate, message


def docker(*args, data=None):
    return subprocess.check_output(["docker", *args], input=data, timeout=60)


def wait_for(check):
    for _ in range(100):
        try:
            if check():
                return
        except (OSError, http.client.HTTPException, RuntimeError):
            pass
        time.sleep(0.2)
    raise RuntimeError("Service did not become ready")


class Endpoint:
    def __init__(self, port, tls):
        self.port, self.tls = port, tls

    def request(self, path, token=None, method=None, expected=None, **fields):
        conn = http.client.HTTPSConnection("127.0.0.1", self.port, context=self.tls, timeout=5)
        try:
            headers = {"Content-Type": "application/json"}
            if token:
                headers["Authorization"] = f"Bearer {token}"
            conn.request(
                method or ("POST" if fields else "GET"),
                path,
                json.dumps(fields).encode() if fields else None,
                headers,
            )
            response = conn.getresponse()
            body = response.read()
            if not (response.status == expected if expected else 200 <= response.status < 300):
                raise RuntimeError(f"{path} returned {response.status}: {body[:150]!r}")
            return json.loads(body) if body else None
        finally:
            conn.close()

    def api(self, path, *args, **kwargs):
        return self.request("/api/v1/" + path, *args, **kwargs)

    def socket(self, page, token):
        from websockets.sync.client import connect

        return connect(
            f"wss://127.0.0.1:{self.port}/api/v1/pages/{page}/sync",
            ssl=self.tls,
            proxy=None,
            open_timeout=5,
            close_timeout=2,
            additional_headers={"Authorization": f"Bearer {token}"},
        )


def write_page(api, page, writer, initial, changes, *, observer=None):
    with ExitStack() as stack:
        ws = stack.enter_context(api.socket(page["id"], writer))
        check_open(ws, page, initial)
        if observer is not None:
            reader = stack.enter_context(api.socket(page["id"], observer))
            check_open(reader, page, initial)
        for revision, push in enumerate(changes["pushes"], 1):
            ws.send(message(push))
            check_applied(json.loads(ws.recv(timeout=5)), push, revision)
            if observer is not None:
                check_applied(json.loads(reader.recv(timeout=5)), push, revision)
    saved = api.api("pages/" + page["id"], writer)
    check_snapshot(saved, page, len(changes["pushes"]), changes["snapshot"])


def certificate(directory):
    cert = directory / "cert.pem"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
            "-keyout",
            directory / "key.pem",
            "-out",
            cert,
        ],
        check=True,
    )
    (directory / "default.conf").write_text(
        """
server {
    listen 443 ssl;
    ssl_certificate /etc/nginx/conf.d/cert.pem;
    ssl_certificate_key /etc/nginx/conf.d/key.pem;
    location / {
        proxy_pass http://backend:8787;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 1h;
    }
}
"""
    )
    return ssl.create_default_context(cafile=str(cert))


@contextmanager
def container(network, *args):
    cid = docker("run", "-d", "--network", network, *args).decode().strip()
    try:
        yield cid
    finally:
        docker("rm", "-fv", cid)


def exercise(old, new, directory, network, db, db_password):
    tls = certificate(directory)
    password = uuid.uuid4().hex
    owner, viewer = "owner@example.test", "reader@example.test"
    source = "nerveboard_test"

    @contextmanager
    def serve(image, registration=False, database=source):
        url = f"postgres://postgres:{db_password}@pg/{database}"
        with container(
            network,
            "--network-alias",
            "backend",
            "-e",
            f"DATABASE_URL={url}",
            "-e",
            f"NERVEBOARD_ALLOW_REGISTRATION={str(registration).lower()}",
            image,
        ), container(
            network, "-p", "127.0.0.1::443", "-v", f"{directory}:/etc/nginx/conf.d:ro", "nginx:alpine"
        ) as proxy:
            port = int(docker("port", proxy, "443/tcp").split(b":")[-1])
            api = Endpoint(port, tls)
            wait_for(lambda: api.request("/health") == {"status": "ok"})
            print(image, database, "HTTPS health OK, registration", registration)
            yield api

    def backup(database):
        dump = docker("exec", db, "pg_dump", "-U", "postgres", "-Fc", database)
        assert dump.startswith(b"PGDMP")
        print("pg_dump", database, len(dump), "bytes")
        return dump

    def restore(dump, database):
        docker("exec", db, "createdb", "-U", "postgres", "-T", "template0", database)
        docker(
            "exec",
            "-i",
            db,
            "pg_restore",
            "-U",
            "postgres",
            "-d",
            database,
            "--single-transaction",
            "--no-owner",
            "--no-privileges",
            data=dump,
        )

    def state(api, token):
        saved = {
            path: api.api(path, token)
            for path in (
                "workspaces",
                workspace + "/members",
                workspace + "/spaces",
                space + "/members",
                space + "/pages",
                page,
                space + "/issues",
                issue,
                space + "/board",
            )
        }
        check_snapshot(saved[page], minutes, 2, fixture["pilot"]["snapshot"])
        return saved

    def verify(api, expected):
        error = api.api(
            "auth/register",
            expected=403,
            email="closed@example.test",
            password=password,
            display_name="Closed",
        )
        assert error["code"] == "registration_disabled"
        tokens = [
            api.api("auth/login", email=email, password=password)["token"] for email in (owner, viewer)
        ]
        actual = state(api, tokens[0])
        for key in expected:
            assert actual[key] == expected[key], key
        assert api.api(issue, tokens[1]) == expected[issue]
        with api.socket(minutes["id"], tokens[1]) as ws:
            check_open(ws, minutes, fixture["pilot"]["snapshot"], revision=2)
        print("403 registration_disabled, both logins, team, note, issue, board and WSS OK")
        return tokens

    with serve(old, True) as api:
        token = api.api("auth/register", email=owner, password=password, display_name="Owner")["token"]
        reader = api.api("auth/register", email=viewer, password=password, display_name="Reader")["user"]
        workspace = "workspaces/" + api.api("workspaces", token, name="Team")["id"]
        space = "spaces/" + api.api(workspace + "/spaces", token, name="Pilot")["id"]
        for base in (workspace, space):
            api.api(base + "/members", token, email=viewer, role="viewer")
        minutes = api.api(space + "/pages", token, title="Minutes")
        page = "pages/" + minutes["id"]
        task = api.api(space + "/issues", token, title="Release", status="todo")
        fixture = generate("deployment", task["id"])
        issue = "issues/" + task["id"]
        card = api.api(
            space + "/board",
            token,
            id=str(uuid.uuid4()),
            color=0x5145CD,
            width=2.5,
            kind={"type": "issue", "at": {"x": 180, "y": 140}, "issue_id": task["id"]},
        )
        write_page(api, minutes, token, fixture["initial"], fixture["pilot"])
        before = state(api, token)
        assert card["kind"]["issue_id"] == task["id"] and before[space + "/board"] == [card]
    with serve(old) as api:
        verify(api, before)
    original = backup(source)
    with serve(new) as api:
        token, _ = verify(api, before)
        assigned = api.api(
            issue,
            token,
            method="PATCH",
            version=task["version"],
            title=task["title"],
            status="in_progress",
            assignee_id=reader["id"],
        )
        assert assigned["assignee"]["id"] == reader["id"]
        after = state(api, token)
    current = backup(source)
    restore(current, "pilot_restore")
    with serve(new, database="pilot_restore") as api:
        writer, observer = verify(api, after)
        target = api.api(space + "/pages", writer, title="Restored only")
        write_page(api, target, writer, fixture["initial"], fixture["restored"], observer=observer)
        print("Restored database accepts edits and broadcasts them via WSS")
    with serve(new) as api:
        verify(api, after)
        print("Original database unchanged after writing to restored copy")
    restore(original, "pilot_rollback")
    with serve(old, database="pilot_rollback") as api:
        verify(api, before)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3:
        sys.exit("Use python3 scripts/check-deployment.py OLD_IMAGE NEW_IMAGE")
    db_password = uuid.uuid4().hex
    net = "pilot-" + uuid.uuid4().hex
    with ExitStack() as stack:
        tmp = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        docker("network", "create", net)
        stack.callback(docker, "network", "rm", net)
        pg = stack.enter_context(
            container(
                net,
                "--network-alias",
                "pg",
                "--tmpfs",
                "/var/lib/postgresql",
                "-e",
                "POSTGRES_DB=nerveboard_test",
                "-e",
                f"POSTGRES_PASSWORD={db_password}",
                "postgres:18",
            )
        )
        wait_for(
            lambda: subprocess.call(
                ["docker", "exec", pg, "pg_isready", "-q", "-h", "127.0.0.1", "-U", "postgres"]
            )
            == 0
        )
        exercise(*sys.argv[1:], tmp, net, pg, db_password)
    print("Deployment checks passed")
