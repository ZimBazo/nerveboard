"""Acceptance selection and stop conditions. No services, builds, GUI or real packages."""
import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from importlib import import_module
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import accept_macos as accept

URL = "postgres://runner@127.0.0.1:55433/isolated_test"


class SelectionTests(unittest.TestCase):
    def cli(self, *args):
        return subprocess.run(["/bin/bash", "scripts/accept-macos.sh", *args], cwd=accept.ROOT,
                              env={"PATH": os.environ["PATH"]}, timeout=10, text=True, capture_output=True)

    def test_real_wrapper_help_and_dry_run_without_database_or_fixture(self):
        help_text = self.cli("--help")
        self.assertEqual(help_text.returncode, 0, help_text.stderr)
        self.assertIn("TEST_DATABASE_URL", help_text.stdout)
        result = self.cli("--dry-run", "--scenario", "duo", "--scenario", "issue-restart",
                          "--oversized-undo", "--fixture", "target/absent.json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("bash scripts/package-macos.sh --test-identity", result.stdout)
        self.assertIn("scripts/native-recovery.py --oversized-undo --fixture target/absent.json", result.stdout)
        self.assertEqual([line.split()[0] for line in result.stdout.splitlines()],
                         ["websockets", "database", "server", "test-package", "test-signature",
                          "native-duo", "native-issue-restart", "oversized-undo"])

    def test_reject_implicit_ambiguous_or_unapproved_requests(self):
        self.assertEqual(self.cli().returncode, 2)
        for args in (["--dry-run"], ["--off"], ["--all"], ["--deployment"], ["--oversized-undo"],
                     ["--fixture", "x"], ["--scenario", "duo", "--scenario", "duo"],
                     *[["--scenario", s] for s in ["bundle", "nervbot", "pilot-team", "../duo", "oversized-undo"]]):
            with self.subTest(args=args), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as err:
                accept.options(args)
            self.assertEqual(err.exception.code, 2)

    def test_exact_allowlist_and_no_glob_dispatch(self):
        scripts = {p.stem.removeprefix("native-") for p in (accept.ROOT / "scripts").glob("native-*.py")}
        self.assertEqual(len(accept.SCENARIOS), 22)
        self.assertEqual(set(accept.SCENARIOS), scripts - {"pilot-team", "nervbot", "bundle"})
        for scenario in accept.SCENARIOS:
            steps = list(accept.plan(accept.options(["--scenario", scenario])))
            self.assertEqual([s.name for s in steps], ["database", "server", "test-package", "test-signature",
                                                        "native-" + scenario])
            self.assertEqual(steps[-1].command[-1], "scripts/native-" + scenario + ".py")

    def test_independent_stages(self):
        def steps(flag):
            return list(accept.plan(accept.options([flag])))
        self.assertEqual([s.name for s in steps("--database")], ["database"])
        self.assertEqual([s.name for s in steps("--pilot-team")], ["websockets", "database", "server", "pilot-team"])
        self.assertEqual([s.name for s in steps("--network")], ["database", "server", "space-transfer", "network"])
        self.assertEqual(steps("--compose-config")[0].command[-2:], ["config", "--quiet"])
        for step in steps("--offline") + steps("--package"):
            self.assertFalse(step.database)
            self.assertNotIn(step.command[0], ("docker", "psql"))
        self.assertIn("HEAD", steps("--package")[0].command)
        self.assertEqual(steps("--package")[2].cwd, Path("<run>/source"))
        self.assertNotIn("--test-identity", steps("--package")[2].command)
        offline = {s.name: s.command for s in steps("--offline")}
        self.assertEqual(sum(cmd[1:2] == ["clippy"] and cmd[-2:] == ["-D", "warnings"]
                             for cmd in offline.values()), 3)
        self.assertIn("unittest", offline["python"])
        self.assertIn("native-tests,isolated-test-identity", offline["desktop-isolated"])
        self.assertIn("block_pushes", offline["block-pushes"])


class ExecutionTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        self.target = self.root / "target"
        self.server = self.target / "debug/nerveboard-server"
        self.app = self.target / "native-test/debug/Nervboard Native Test.app"
        self.client = self.app / "Contents/MacOS/nerveboard-desktop"
        self.console = io.StringIO()
        stack.enter_context(contextlib.redirect_stdout(self.console))
        stack.enter_context(contextlib.redirect_stderr(self.console))
        stack.enter_context(patch.dict(os.environ, dict(TEST_DATABASE_URL=URL, DATABASE_URL="private",
            PGHOSTADDR="external", PGPASSWORD="private", NERVEBOARD_TEST_KEYCHAIN="private",
            NERVBOT_API_KEY="private", HTTPS_PROXY="private", RECOVERY_SERVER="private"), clear=True))
        stack.enter_context(patch.multiple(accept, TARGET=self.target, SERVER=self.server))
        stack.enter_context(patch.multiple(accept.identity, APP=self.app, CLIENT=self.client))
        self.handshake = stack.enter_context(patch.object(accept.identity, "verify_bundle"))
        self.inputs = stack.enter_context(patch.object(accept, "inputs",
                                         return_value=dict(revision="abcd1234", files={"a": "hash"})))
        stack.enter_context(patch.object(accept, "git", return_value=""))
        self.space = stack.enter_context(patch.object(accept.shutil, "disk_usage"))
        self.space.return_value.free = 3 * 1024**3
        self.calls = []
        self.fail = None
        self.ready = True
        self.output = {}
        self.change = None
        stack.enter_context(patch.object(accept.subprocess, "run", side_effect=self.command))

    def command(self, cmd, **kwargs):
        self.calls.append(cmd)
        self.assertNotIn("private", kwargs["env"].values())
        self.assertIs(kwargs["stdin"], subprocess.DEVNULL)
        self.assertNotIn(URL, str(cmd))
        if "--ignored" in cmd or any(str(c).startswith("scripts/native-") for c in cmd):
            self.assertEqual(kwargs["env"]["TEST_DATABASE_URL"], URL)
        else:
            self.assertNotIn("TEST_DATABASE_URL", kwargs["env"])
        if cmd[0] == "psql":
            self.assertEqual(kwargs["env"]["PGHOST"], "127.0.0.1")
            return subprocess.CompletedProcess(cmd, 0, b"t\n" if self.ready else b"f\n")
        if self.fail in cmd:
            return subprocess.CompletedProcess(cmd, 42, URL.encode())
        if "build" in cmd:
            self.server.parent.mkdir(parents=True, exist_ok=True)
            self.server.write_bytes(b"server")
        if "--test-identity" in cmd:
            self.assertFalse(self.app.exists())
            self.client.parent.mkdir(parents=True)
            self.client.write_bytes(b"client")
        if self.change and "scripts/native-duo.py" in cmd:
            self.change.write_bytes(b"replaced")
        stdout = next((v for k, v in self.output.items() if k in cmd), b"ok")
        return subprocess.CompletedProcess(cmd, 0, stdout)

    def launch(self, *flags):
        return accept.run(accept.options(flags))

    def report(self):
        [out] = (self.target / "acceptance").iterdir()
        return out

    def test_invalid_database_fails_before_any_work_and_without_fallback(self):
        for url in (None, "", "postgres://r@host:5555/db_test", "postgres://r@localhost:5555/main",
                    URL + "?a", URL + "#a", URL.replace("runner", "runner:private"),
                    URL.replace(":55433", ""), URL.replace("runner@", "")):
            if url is None:
                del os.environ["TEST_DATABASE_URL"]
            else:
                os.environ["TEST_DATABASE_URL"] = url
            with self.subTest(url=url), self.assertRaises(RuntimeError) as err:
                self.launch("--offline", "--network")
            self.assertNotIn("private", str(err.exception))
        self.inputs.assert_not_called()
        self.assertEqual(self.calls, [])

    def test_invalid_fixture_before_database_and_no_real_default(self):
        with self.assertRaises(RuntimeError):
            self.launch("--oversized-undo", "--fixture", str(self.root / "absent.json"))
        self.assertEqual(self.calls, [])

    def test_database_readiness_and_disk_guard_prevent_build(self):
        self.ready = False
        self.assertNotEqual(self.launch("--network"), 0)
        self.ready = True
        self.space.return_value.free -= 1
        self.assertNotEqual(self.launch("--scenario", "duo"), 0)
        self.assertEqual([c[0] for c in self.calls], ["psql", "psql"])

    def test_stops_on_build_signature_or_handshake_failures(self):
        for token in ("build", "--test-identity", "codesign"):
            self.calls.clear()
            self.fail = token
            self.assertEqual(self.launch("--scenario", "duo"), 42)
            self.assertIn(token, self.calls[-1])
        self.handshake.assert_not_called()
        self.fail = None
        self.handshake.side_effect = RuntimeError("driver mismatch")
        self.assertNotEqual(self.launch("--scenario", "duo"), 0)
        self.assertEqual(self.calls[-1][0], "codesign")
        self.assertNotIn(URL, self.console.getvalue())
        for log in (self.target / "acceptance").glob("*/*.log"):
            self.assertNotIn(URL.encode(), log.read_bytes())

    def test_backup_and_verified_windows_in_order(self):
        self.client.parent.mkdir(parents=True)
        self.client.write_bytes(b"previous")
        recovery = import_module("native-recovery")
        with patch.object(recovery, "load_oversized_fixture") as fixture:
            self.assertEqual(self.launch("--pilot-team", "--scenario", "duo", "--scenario", "recovery",
                                         "--oversized-undo", "--fixture", "test.json"), 0)
            fixture.assert_called_once_with(Path("test.json"))
        self.handshake.assert_called_once_with()
        backup = self.report() / "previous" / self.app.name
        self.assertEqual((backup / self.client.relative_to(self.app)).read_bytes(), b"previous")
        self.assertEqual(self.client.read_bytes(), b"client")
        self.assertEqual(sum("build" in c for c in self.calls), 1)
        self.assertEqual(sum("--test-identity" in c for c in self.calls), 1)
        self.assertEqual(sum(c[0] == "psql" for c in self.calls), 5)
        self.assertEqual([c[3] for c in self.calls if "-u" in c],
                         ["scripts/native-pilot-team.py", "scripts/native-duo.py", "scripts/native-recovery.py",
                          "scripts/native-recovery.py"])
        self.assertEqual(self.calls[-2][-3:], ["--oversized-undo", "--fixture", Path("test.json")])

    def test_redirected_paths_never_replace_previous_files(self):
        other = self.root / "other"
        other.mkdir()
        self.target.symlink_to(other, target_is_directory=True)
        with self.assertRaises(RuntimeError):
            self.launch("--scenario", "duo")
        self.assertEqual(self.calls, [])
        self.assertFalse(list(other.iterdir()))
        self.target.unlink()
        self.app.parent.mkdir(parents=True)
        self.app.symlink_to(other, target_is_directory=True)
        self.assertNotEqual(self.launch("--scenario", "duo"), 0)
        self.assertTrue(self.app.is_symlink())
        self.assertFalse(any("--test-identity" in cmd for cmd in self.calls))

    def test_source_change_stops_before_next_step(self):
        self.inputs.side_effect = [self.inputs.return_value, self.inputs.return_value, dict(revision="changed")]
        self.assertNotEqual(self.launch("--network"), 0)
        self.assertEqual(self.calls, [accept.DATABASE])

    def test_zero_exit_cannot_hide_missing_network_coverage(self):
        self.assertNotEqual(self.launch("--network"), 0)
        self.assertNotIn("nerveboard-e2e", self.calls[-2])
        self.output["space_transfer"] = b"test transfer_space_ownership ... ok\n"
        self.assertNotEqual(self.launch("--network"), 0)
        self.assertIn("nerveboard-e2e", self.calls[-2])
        cases = [f"test {group}::case_{i} ... ok\n".encode()
                 for group, count in {"issues": 3, "links": 2, "live": 2, "recovery": 3, "pages": 7}.items()
                 for i in range(count)]
        self.output["nerveboard-e2e"] = b"".join(cases[:-1] + [cases[0]])
        self.assertNotEqual(self.launch("--network"), 0)
        self.output["nerveboard-e2e"] = b"".join(cases + [b"test pages::another ... ok\n"])
        self.assertEqual(self.launch("--network"), 0)

    def test_replaced_binary_is_detected_after_last_window(self):
        for self.change in (self.server, self.client):
            with self.subTest(binary=self.change.name):
                self.assertNotEqual(self.launch("--scenario", "duo"), 0)
                self.assertIn("scripts/native-duo.py", self.calls[-2])

    def test_offline_cache_stays_in_target_and_resource_warnings_fail(self):
        os.environ["CARGO_TARGET_DIR"] = str(self.root / "outside")
        self.assertNotEqual(self.launch("--offline"), 0)
        self.assertFalse(any("clippy" in cmd for cmd in self.calls))
        os.environ["CARGO_TARGET_DIR"] = str(self.target / "cache")
        self.output["unittest"] = b"ResourceWarning: unclosed file\n"
        self.assertNotEqual(self.launch("--offline"), 0)
        self.assertIn("unittest", self.calls[-1])

    def test_failed_native_command_still_checks_isolation_and_skips_later_scenarios(self):
        self.fail = "scripts/native-recovery.py"
        self.assertEqual(self.launch("--scenario", "recovery", "--scenario", "duo"), 42)
        self.assertEqual(self.calls[-1][0], "psql")
        self.assertFalse(any("scripts/native-duo.py" in cmd for cmd in self.calls))
        self.assertIn("FAIL [native-recovery]", (self.report() / "results.md").read_text())


if __name__ == "__main__":
    unittest.main()
