"""Plan and run explicitly selected local macOS checks, without managing services."""
import argparse
import datetime
import hashlib
import json
import os
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from importlib import import_module
from pathlib import Path
from urllib.parse import urlsplit

import native_identity as identity

ROOT = identity.ROOT
TARGET = identity.TARGET
SERVER = TARGET / "debug/nerveboard-server"
SCENARIOS = (
    "first-run", "smoke", "studio", "typing", "duo", "block-kinds", "bold", "block-groups",
    "recovery", "recovery-move", "recovery-before-ack", "recovery-refusal", "recovery-resolution",
    "issue-link", "issue-create", "issue-concurrent", "issue-restart", "issue-assignee",
    "archive", "task-cycle", "settings-roles", "server-switch", "mods",
)
PYTHON = [sys.executable, "-B"]
TEST = ["cargo", "test", "--offline", "--locked"]
# The operator owns a separate, empty cluster. Never create, clean up or stop a database here.
DATABASE = ["psql", "-XqwAt", "-v", "ON_ERROR_STOP=1", "-c", """
SELECT current_setting('server_version_num')::int / 10000 = 18
   AND inet_server_addr() IN ('127.0.0.1'::inet, '::1'::inet)
   AND has_database_privilege(current_database(), 'CREATE')
   AND NOT EXISTS (SELECT FROM pg_namespace
                   WHERE nspname !~ '^pg_' AND nspname NOT IN ('public', 'information_schema'))
   AND NOT EXISTS (SELECT FROM pg_class WHERE relnamespace='public'::regnamespace)
   AND NOT EXISTS (SELECT FROM pg_stat_activity WHERE datname=current_database() AND pid<>pg_backend_pid())
"""]


def options(argv):
    parser = argparse.ArgumentParser(prog="bash scripts/accept-macos.sh", allow_abbrev=False,
        description="Select checks explicitly. No deployment, Keychain or automatic service startup.",
        epilog="Database steps require TEST_DATABASE_URL with a local test role, port and *_test database. "
               "No password in the URL. Use a private .pgpass for the synthetic instance. "
               "Run only authorized scenarios. Logs stay in target/acceptance/.")
    parser.add_argument("--dry-run", action="store_true", help="print the plan without checks, builds or files")
    parser.add_argument("--offline", action="store_true", help="Rust, Python and shell checks without DB or Docker")
    parser.add_argument("--compose-config", action="store_true", help="validate Compose configuration only")
    parser.add_argument("--package", action="store_true", help="package and verify product from a Git HEAD archive")
    parser.add_argument("--database", action="store_true", help="check readiness of a dedicated empty PostgreSQL 18")
    parser.add_argument("--network", action="store_true", help="run server and network tests requiring PostgreSQL")
    parser.add_argument("--pilot-team", action="store_true", help="eight accounts over WebSocket without GUI")
    parser.add_argument("--scenario", action="append", default=[], choices=SCENARIOS, metavar="NAME",
                        help="one GPUI scenario, repeat in desired order. Choices: " + ", ".join(SCENARIOS))
    parser.add_argument("--oversized-undo", action="store_true", help="run large undo separately after other windows")
    parser.add_argument("--fixture", type=Path, help="explicit Rust JSON file for --oversized-undo")
    args = parser.parse_args(argv)
    if args.oversized_undo != (args.fixture is not None):
        parser.error("use --oversized-undo and --fixture PATH together")
    if len(set(args.scenario)) != len(args.scenario):
        parser.error("each scenario may be requested only once")
    if not any((args.offline, args.compose_config, args.package, args.database, args.network,
                args.pilot_team, args.scenario, args.oversized_undo)):
        parser.error("select at least one check (see --help)")
    return args


@dataclass
class Step:
    name: str
    command: list
    build: bool = False
    database: bool = False
    cwd: Path = ROOT


def offline():
    yield Step("rustc", ["rustc", "-Vv"])
    yield Step("cargo", ["cargo", "--version"])
    yield Step("fmt", ["cargo", "fmt", "--all", "--check"])
    for label, features in (("clippy", []), ("clippy-native", ["native-tests"]),
                            ("clippy-isolated", ["native-tests", "isolated-test-identity"])):
        flags = ["--features", ",".join("nerveboard-desktop/" + f for f in features)] if features else []
        yield Step(label, ["cargo", "clippy", "--offline", "--locked", "--workspace", "--all-targets",
                           *flags, "--", "-D", "warnings"], build=True)
    yield Step("workspace", [*TEST, "--workspace"], build=True)
    yield Step("block-pushes", [*TEST, "-p", "nerveboard-e2e", "--example", "block_pushes"], build=True)
    for label, features in (("desktop", "native-tests"), ("desktop-isolated", "native-tests,isolated-test-identity")):
        yield Step(label, [*TEST, "-p", "nerveboard-desktop", "--features", features], build=True)
    yield Step("python", [*PYTHON, "-W", "always::ResourceWarning", "-m", "unittest", "discover",
                          "-s", "scripts/tests", "-v"], build=True)
    yield Step("syntax", [*PYTHON, "-c", "import ast, pathlib\nfor p in pathlib.Path('scripts').rglob('*.py'):\n"
                          "    ast.parse(p.read_text(), filename=str(p))"])
    for script in sorted((ROOT / "scripts").glob("*.sh")):
        yield Step("syntax-" + script.stem, ["bash", "-n", str(script.relative_to(ROOT))])


def plan(args, out=Path("<run>")):
    if args.offline:
        yield from offline()
    if args.compose_config:
        yield Step("compose-config", ["docker", "compose", "--env-file", ".env.example", "-p", "nerveboard2",
                                      "--profile", "server", "config", "--quiet"])
    if args.package:
        source = out / "source"
        archive = out / "Nervboard-macos-arm64.zip"
        app = out / "verify/Nervboard.app"
        yield Step("archive", ["git", "archive", "--prefix=source/", "-o", out / "source.tar", "HEAD"])
        yield Step("extract", ["tar", "-xf", out / "source.tar", "-C", out])
        yield Step("package", ["bash", "scripts/package-macos.sh"], build=True, cwd=source)
        yield Step("zip", ["ditto", "-c", "-k", "--keepParent", source / "target/debug/Nervboard.app", archive])
        yield Step("unzip", ["ditto", "-x", "-k", archive, app.parent])
        yield Step("signature", ["codesign", "--verify", "--deep", "--strict", app])
        yield Step("arch", ["lipo", "-verify_arch", "arm64", app / "Contents/MacOS/nerveboard-desktop"])
    windows = bool(args.scenario or args.oversized_undo)
    if args.pilot_team or args.oversized_undo:
        yield Step("websockets", [*PYTHON, "-c", "import websockets\nfrom websockets.sync.client import connect\n"
                                   "if websockets.__version__.split('.')[0] != '15': raise SystemExit('Need websockets 15')"])
    if args.database or args.network or args.pilot_team or windows:
        yield Step("database", DATABASE)
    if args.network or args.pilot_team or windows:
        yield Step("server", ["cargo", "build", "--offline", "--locked", "-p", "nerveboard-server"], build=True)
    if args.network:
        yield Step("space-transfer", [*TEST, "-p", "nerveboard-server", "--test", "space_transfer",
                                      "--", "--ignored"], build=True, database=True)
        yield Step("network", [*TEST, "-p", "nerveboard-e2e", "--", "--ignored"], build=True, database=True)
    if args.pilot_team:
        yield Step("pilot-team", [*PYTHON, "-u", "scripts/native-pilot-team.py"], build=True, database=True)
    if windows:
        yield Step("test-package", ["bash", "scripts/package-macos.sh", "--test-identity"], build=True)
        yield Step("test-signature", ["codesign", "--verify", "--deep", "--strict", identity.APP])
    for scenario in args.scenario:
        yield Step("native-" + scenario, [*PYTHON, "-u", f"scripts/native-{scenario}.py"], database=True)
    if args.oversized_undo:
        yield Step("oversized-undo", [*PYTHON, "-u", "scripts/native-recovery.py", "--oversized-undo",
                                      "--fixture", args.fixture], database=True)


def database_url():
    if not os.environ.get("TEST_DATABASE_URL"):
        raise RuntimeError("Set TEST_DATABASE_URL explicitly for the isolated test database")
    url = import_module("native-smoke").test_database_url()
    db = urlsplit(url)
    if not db.port or not db.username or db.password is not None or not re.fullmatch("[A-Za-z0-9_-]+", db.username):
        raise RuntimeError("Use an explicit role and port, without a password in TEST_DATABASE_URL (see --help)")
    return url


def environment():
    allowed = {"HOME", "USER", "LOGNAME", "PATH", "SHELL", "TMPDIR", "LANG", "TZ", "__CF_USER_TEXT_ENCODING",
               "SDKROOT", "DEVELOPER_DIR", "CARGO_HOME", "RUSTUP_HOME"}
    env = {k: v for k, v in os.environ.items() if k in allowed}
    return dict(env, CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0", CARGO_TARGET_DIR=str(TARGET),
                CARGO_TERM_COLOR="never", GIT_OPTIONAL_LOCKS="0")


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, env=environment(), text=True).rstrip()


def sha256(path):
    if path.resolve() != path or not path.is_file():
        raise RuntimeError(f"Expected a regular file inside this checkout: {path}")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inputs():
    files = git("ls-files", "--cached", "--others", "--exclude-standard", "-z").split("\0")
    return dict(revision=git("rev-parse", "HEAD"),
                files={name: sha256(ROOT / name) for name in files if name and not name.endswith(".md")})


def preserve_bundle(out):
    app = identity.APP
    if app.resolve() != app:
        raise RuntimeError("Refusing redirected test package path")
    if app.exists():
        if not app.is_dir():
            raise RuntimeError("Test package must be a directory")
        backup = out / "previous"
        backup.mkdir()
        app.rename(backup / app.name)


def check_database(url, log):
    db = urlsplit(url)
    env = dict(environment(), PGHOST=db.hostname, PGPORT=str(db.port), PGUSER=db.username,
               PGDATABASE=db.path[1:], PGCONNECT_TIMEOUT="5")
    result = subprocess.run(DATABASE, cwd=ROOT, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=log)
    if result.returncode or result.stdout.strip() != b"t":
        raise RuntimeError(f"PostgreSQL 18 readiness or isolation check failed (psql exit {result.returncode})")
    log.write(b"PostgreSQL 18 ready, schema and connection checks passed\n")


def check_network_coverage(name, output):
    # Cargo also returns zero when the filter selected no tests.
    passed = set(re.findall(rb"^test ([\w:]+) \.\.\. ok$", output, re.MULTILINE))
    if name == "space-transfer" and b"transfer_space_ownership" not in passed:
        raise RuntimeError("Missing successful transfer_space_ownership")
    if name == "network":
        for group, count in ((b"pages", 7), (b"issues", 3), (b"links", 2), (b"live", 2), (b"recovery", 3)):
            if sum(test.startswith(group + b"::") for test in passed) < count:
                raise RuntimeError(f"Expected at least {count} passed tests in {group.decode()}")


def check_binaries(binaries):
    for path, expected in binaries.items():
        if sha256(path) != expected:
            raise RuntimeError(f"Build changed during acceptance: {path.name}")


def execute(step, out, url, binaries, log):
    if step.name == "database":
        check_database(url, log)
        return 0
    if step.build:
        free = shutil.disk_usage(ROOT).free
        log.write(f"Free bytes before build: {free}\n".encode())
        if free < 3 * 1024**3:
            raise RuntimeError("Less than 3 GiB free, stopping before build")
    check_binaries(binaries)
    if step.name == "test-package":
        preserve_bundle(out)
    env = environment()
    # Only offline runs may reuse an explicit local Cargo cache. Native scripts
    # and the packager require the checkout's target/debug paths.
    if not url and step.build and step.name != "package" and os.environ.get("CARGO_TARGET_DIR"):
        cache = ROOT / os.environ["CARGO_TARGET_DIR"]
        if cache.resolve() != cache or not cache.is_relative_to(TARGET):
            raise RuntimeError("CARGO_TARGET_DIR must be under this checkout's target/")
        env["CARGO_TARGET_DIR"] = str(cache)
        log.write(f"Cargo target: {cache}\n".encode())
    if step.database:
        env["TEST_DATABASE_URL"] = url
    result = subprocess.run(step.command, cwd=step.cwd, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    output = result.stdout
    if url:
        output = output.replace(url.encode(), b"[test database]")
    log.write(output)
    log.write(f"\nCommand exit: {result.returncode}\n".encode())
    log.flush()
    if step.database:
        check_database(url, log)
    if result.returncode:
        return result.returncode
    check_binaries(binaries)
    if step.name == "python" and b"ResourceWarning:" in output:
        raise RuntimeError("ResourceWarning in Python test output")
    if step.command[:2] == TEST[:2]:
        if step.database:
            check_network_coverage(step.name, output)
        with (out / "ignored.txt").open("ab") as ignored:
            for line in output.splitlines():
                if line.startswith(b"test ") and b" ... ignored" in line:
                    ignored.write(step.name.encode() + b" " + line + b"\n")
    if step.name == "server":
        binaries[SERVER] = sha256(SERVER)
    if step.name == "test-signature":
        identity.verify_bundle()
        binaries[identity.CLIENT] = sha256(identity.CLIENT)
    return 0


def run(args):
    if args.dry_run:
        details = {"database": "check PostgreSQL 18, loopback, CREATE permission, schemas and connections",
                   "websockets": "check websockets 15", "syntax": "parse scripts/**/*.py",
                   "test-package": "back up previous app, then bash scripts/package-macos.sh --test-identity",
                   "test-signature": "codesign --verify --deep --strict, test identity + driver handshake"}
        for step in plan(args):
            print(step.name, details.get(step.name, shlex.join(map(str, step.command))))
        return 0
    url = database_url() if any(step.name == "database" for step in plan(args)) else None
    if args.oversized_undo:
        import_module("native-recovery").load_oversized_fixture(args.fixture)
    root = TARGET / "acceptance"
    if root.resolve() != root:
        raise RuntimeError("Refusing redirected acceptance directory")
    baseline = inputs()
    root.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix=baseline["revision"][:8] + ".", dir=root))
    print(out, flush=True)
    (out / "changes.txt").write_text(git("status", "--short") + "\n")
    (out / "inputs.json").write_text(json.dumps(baseline, indent=2) + "\n")
    binaries = {}
    with (out / "results.md").open("x") as report:
        print("# Приёмка на одном Mac\n", file=report)
        print(f'Git `{baseline["revision"]}` · {datetime.datetime.now(datetime.timezone.utc).isoformat()} '
              f'· {platform.machine()} · Python {platform.python_version()}\n', file=report)
        for step in plan(args, out):
            print("Running", step.name, flush=True)
            start = time.monotonic()
            with (out / (step.name + ".log")).open("xb") as log:
                try:
                    if inputs() != baseline:
                        raise RuntimeError("Source files changed before step")
                    code = execute(step, out, url, binaries, log)
                    if inputs() != baseline:
                        raise RuntimeError("Source files changed during step")
                except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
                    log.write(f"\n{error}\n".encode())
                    code = 1
                status = "PASS" if code == 0 else "FAIL"
                elapsed = time.monotonic() - start
                print(f"- {status} [{step.name}]({step.name}.log) (exit {code}, {elapsed:.3f} s)",
                      file=report, flush=True)
                if code:
                    print(f"{step.name} failed, see {out / 'results.md'}", file=sys.stderr)
                    return code
        for path, digest in binaries.items():
            print(f"- SHA-256 `{path.name}` `{digest}`", file=report)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(run(options(sys.argv[1:])))
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
