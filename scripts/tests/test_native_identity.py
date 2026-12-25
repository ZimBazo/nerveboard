"""Identity guards only: no GUI, Launch Services, database, network or Keychain."""
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import unittest
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import native_identity as identity


class NativeIdentityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        identity.TARGET.mkdir(exist_ok=True)

    def settings(self):
        return {"NERVEBOARD_DATA_DIR": str(identity.TARGET / "native-runs/synthetic-unique/client-a"),
                "NERVEBOARD_SERVER_URL": "http://127.0.0.1:49152", "GPUI_KIT_DRIVER": "stdin"}

    def manifest(self, *, isolated=True, driver=True):
        return dict(identity.IDENTITIES["test" if isolated else "product"],
                    isolated=isolated, driver=driver, protocol=identity.PROTOCOL)

    def test_product_plist_unchanged_and_test_fields_distinct(self):
        template = plistlib.loads((identity.ROOT / "packaging/macos/Info.plist").read_bytes())
        product = plistlib.loads(identity.render_plist("0.1.0", isolated=False))
        expected = dict(template, CFBundleVersion="0.1.0", CFBundleShortVersionString="0.1.0",
                        CFBundleIdentifier=identity.IDENTITIES["product"]["bundle_id"],
                        CFBundleName=identity.IDENTITIES["product"]["app_name"],
                        CFBundleDisplayName=identity.IDENTITIES["product"]["app_name"])
        self.assertEqual(product, expected)
        test = plistlib.loads(identity.render_plist("0.1.0", isolated=True))
        for field in ("CFBundleIdentifier", "CFBundleName", "CFBundleDisplayName"):
            self.assertNotEqual(test[field], product[field])
        for field in ("app_name", "bundle_id", "keychain_service"):
            self.assertNotEqual(identity.TEST[field], identity.IDENTITIES["product"][field])
        self.assertEqual(identity.CLIENT, identity.APP / "Contents/MacOS/nerveboard-desktop")
        self.assertEqual(identity.APP.parent, identity.TARGET / "native-test/debug")

    def test_manifest_refuses_product_stale_and_non_driver_binaries(self):
        identity.check_manifest(self.manifest(), driver=True)
        for actual in ({}, self.manifest(isolated=False), self.manifest(driver=False),
                       dict(self.manifest(), keychain_service="Nervboard.NervBot.v1"),
                       dict(self.manifest(), protocol="stale")):
            with self.subTest(actual=actual), self.assertRaises(RuntimeError):
                identity.check_manifest(actual, driver=True)

    def test_environment_disables_inherited_providers_profiles_proxies_and_capabilities(self):
        inherited = {"PATH": os.defpath, "NERVBOT_API_KEY": "real-never-use", "NERVBOT_BASE_URL": "https://external.test",
                     "NERVBOT_MODEL": "real", "NERVEBOARD_DATA_DIR": "/real", "NERVEBOARD_TEST_KEYCHAIN": "synthetic-local",
                     "NERVEBOARD_TEST_NERVBOT": "local-mock", "HTTPS_PROXY": "https://external.test",
                     "ALL_PROXY": "external.test", "GPUI_KIT_DRIVER_FOREGROUND": "1"}
        env = identity.launch_environment(self.settings(), inherited)
        self.assertEqual(env["NERVEBOARD_TEST_SYNTHETIC"], "1")
        self.assertEqual(env["NERVEBOARD_SERVER_URL"], self.settings()["NERVEBOARD_SERVER_URL"])
        self.assertFalse(any(k.startswith("NERVBOT_") for k in env))
        for key in ("NERVEBOARD_TEST_KEYCHAIN", "NERVEBOARD_TEST_NERVBOT", "HTTPS_PROXY", "ALL_PROXY", "GPUI_KIT_DRIVER_FOREGROUND"):
            self.assertNotIn(key, env)
        self.assertEqual(inherited["NERVBOT_API_KEY"], "real-never-use")

    def test_missing_profile_or_server_does_not_fall_back(self):
        for key in ("NERVEBOARD_DATA_DIR", "NERVEBOARD_SERVER_URL"):
            for replacement in (None, ""):
                settings = self.settings()
                if replacement is None:
                    del settings[key]
                else:
                    settings[key] = replacement
                with self.subTest(key=key, value=replacement), self.assertRaises(RuntimeError):
                    identity.launch_environment(settings, self.settings())

    def test_local_urls_reject_defaults_remote_implicit_and_ambiguous_addresses(self):
        for url in ("http://127.0.0.1:49152", "http://[::1]:49153/v1"):
            self.assertEqual(identity.local_url(url), url)
        for url in ("", "http://127.0.0.1", "http://127.0.0.1:80", "http://127.0.0.1:8787",
                    "http://127.0.0.1:8788", "http://localhost:49152", "http://external.test:49152",
                    "http://2130706433:49152", "http://127.1:49152", "http://127.0.0.1:0", "http://127.0.0.1:65536",
                    "http://user:pass@127.0.0.1:49152", "http://127.0.0.1:49152?", "http://127.0.0.1:49152#",
                    "https://127.0.0.1:49152", " http://127.0.0.1:49152", "http://127.0.0.1:49152\n",
                    "http://127.0.0.1:49152/\x7f"):
            with self.subTest(url=url), self.assertRaises(RuntimeError):
                identity.local_url(url)

    def test_profile_paths_and_symlink_escapes(self):
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as outside:
            target = Path(tmp).resolve()
            path = target / "native-runs/unique/client"
            self.assertEqual(identity.profile_path(str(path), target), path)
            (target / "native-runs").mkdir()
            (target / "native-runs/escape").symlink_to(outside, target_is_directory=True)
            (target / "dev").mkdir()
            (target / "native-runs/product").symlink_to(target / "dev", target_is_directory=True)
            (target / "native-runs/alias").symlink_to(target / "native-runs", target_is_directory=True)
            for path in ("", "target/run/client", str(target), str(target / "single"),
                         str(target / "../foreign/client"), str(target / "native-runs/escape/client"),
                         str(target / "native-runs/product/client"), str(target / "native-runs/alias/client")):
                with self.subTest(path=path), self.assertRaises(RuntimeError):
                    identity.profile_path(path, target)

    def test_new_runs_are_unique_and_never_choose_product_dev_profiles(self):
        first, second = identity.new_run_path(), identity.new_run_path()
        self.assertNotEqual(first, second)
        self.assertEqual(first.parent, identity.TARGET / "native-runs")
        identity.profile_path(str(first / "client-a"))
        with self.assertRaises(RuntimeError):
            identity.profile_path(str(identity.TARGET / "dev/nerveboard2-client-a"))

    def test_local_mock_requires_explicit_synthetic_key_and_keychain_opt_in(self):
        mock = {"url": "http://127.0.0.1:49153/v1", "model": "synthetic", "key": "nervboard-test-disposable"}
        env = identity.launch_environment(self.settings(), {}, mock=mock)
        self.assertEqual(env["NERVEBOARD_TEST_NERVBOT"], "local-mock")
        self.assertNotIn("NERVEBOARD_TEST_KEYCHAIN", env)
        keychain_env = identity.launch_environment(self.settings(), {}, mock=mock, keychain=True)
        self.assertEqual(keychain_env["NERVEBOARD_TEST_KEYCHAIN"], "synthetic-local")
        # Keychain restart tests must not be silently masked by a process-only env profile.
        self.assertFalse(any(k.startswith("NERVBOT_") for k in keychain_env))
        for invalid in ({}, dict(mock, url="https://external.test/v1"), dict(mock, key="sk-real-looking"), dict(mock, model="")):
            with self.subTest(mock=invalid), self.assertRaises(RuntimeError):
                identity.launch_environment(self.settings(), {}, mock=invalid)
        with self.assertRaises(RuntimeError):
            identity.launch_environment(self.settings(), {}, keychain=True)
        with self.assertRaises(RuntimeError):
            identity.launch_environment(dict(self.settings(), NERVBOT_API_KEY="smuggled"), {})

    def test_missing_or_old_binary_never_executes(self):
        with tempfile.TemporaryDirectory(dir=identity.TARGET) as tmp:
            binary = Path(tmp) / "explicit-binary"
            for contents in (None, b"old GPUI_KIT_DRIVER binary without handshake"):
                if contents:
                    binary.write_bytes(contents)
                with patch.object(identity.subprocess, "run") as run, self.assertRaises(RuntimeError):
                    identity.verify_binary(binary)
                run.assert_not_called()

    def test_binary_handshake_uses_exact_path_and_scrubbed_environment(self):
        with tempfile.TemporaryDirectory(dir=identity.TARGET) as tmp:
            binary = Path(tmp) / "explicit-binary"
            binary.write_bytes(identity.PROTOCOL.encode())
            with patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(self.manifest()))) as run:
                self.assertEqual(identity.verify_binary(binary), binary)
            self.assertEqual(run.call_args.args[0], [str(binary), "--print-build-identity"])
            self.assertEqual(run.call_args.kwargs["env"], {"PATH": os.defpath})
            with patch.object(identity.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(self.manifest(isolated=False)))):
                with self.assertRaises(RuntimeError):
                    identity.verify_binary(binary)

    def test_bundle_and_child_refuse_before_any_launch_or_keychain(self):
        launcher = import_module("native-bundle")
        with patch.object(identity.subprocess, "Popen") as run, patch.object(identity.subprocess, "run") as command:
            with self.assertRaises(RuntimeError):
                identity.verify_bundle(identity.ROOT / "Nervboard.app")
            with self.assertRaises(RuntimeError):
                with launcher.desktop("/real-profile", None, identity.APP):
                    self.fail("unsafe bundle launched")
            with self.assertRaises(RuntimeError):
                with launcher.smoke.child(identity.ROOT / "Nervboard.app", NERVEBOARD_DATA_DIR="/real-profile"):
                    self.fail("unsafe child launched")
            with self.assertRaises(RuntimeError):
                identity.legacy_keychain_refusal("any-account")
            command.assert_not_called()
            run.assert_not_called()

    def test_bundle_validates_plist_and_binary_together_without_name_lookup(self):
        with tempfile.TemporaryDirectory(dir=identity.TARGET) as tmp:
            app = Path(tmp) / (identity.TEST["app_name"] + ".app")
            contents = app / "Contents"
            contents.mkdir(parents=True)
            plist = contents / "Info.plist"
            with patch.object(identity, "APP", app), patch.object(identity, "verify_binary") as binary:
                plist.write_bytes(identity.render_plist("0.1.0", isolated=False))
                with self.assertRaises(RuntimeError):
                    identity.verify_bundle(app)
                binary.assert_not_called()
                plist.write_bytes(identity.render_plist("0.1.0", isolated=True))
                self.assertEqual(identity.verify_bundle(app), app)
                binary.assert_called_once_with(contents / "MacOS/nerveboard-desktop")

    def test_packager_selects_product_or_test_arguments_with_system_bash_without_building(self):
        # macOS Bash 3.2 + nounset treats expansion of an empty array as an error.
        # Stubs stop at identity verification, before any binary/plist/signature work.
        with tempfile.TemporaryDirectory(dir=identity.TARGET) as tmp:
            tools = Path(tmp)
            for name, code in {
                "uname": "echo Darwin\n",
                "cargo": "printf '%s\\n' cargo \"$@\"\n",
                "python3": "printf '%s\\n' python3 \"$@\"\nexit 48\n",
            }.items():
                path = tools / name
                path.write_text("#!/bin/sh\n" + code)
                path.chmod(0o755)
            for flags, build, profile, test in (
                ([], [], "debug", False),
                (["--release"], ["--release"], "release", False),
                (["--test-identity"], ["--features", "isolated-test-identity,native-tests"], "debug", True),
                (["--test-identity", "--release"], ["--release", "--features", "isolated-test-identity"], "release", True),
            ):
                with self.subTest(flags=flags):
                    result = subprocess.run(["/bin/bash", str(identity.ROOT / "scripts/package-macos.sh"), *flags],
                                            env={"PATH": str(tools) + os.pathsep + os.defpath},
                                            capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 48, result.stderr)
                    expected = ["cargo", "build", "--locked", "-p", "nerveboard-desktop", *build,
                                "python3", "-B", "scripts/native_identity.py", "verify"]
                    if test:
                        expected.append("--test-identity")
                    expected.extend(["--binary", str(identity.TARGET / profile / "nerveboard-desktop")])
                    self.assertEqual(result.stdout.splitlines(), expected)


if __name__ == "__main__":
    unittest.main()
