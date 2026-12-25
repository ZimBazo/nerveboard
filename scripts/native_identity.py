"""Pure identity/launch guards. Importing this module never launches an app or reads secrets."""
import argparse
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import uuid
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
IDENTITIES = json.loads((ROOT / "packaging/macos/identities.json").read_text())
TEST = IDENTITIES["test"]
if any(TEST[key] == IDENTITIES["product"][key] for key in ("app_name", "bundle_id", "keychain_service")):
    raise RuntimeError("Test identity must not share product name, bundle ID or Keychain service")
APP = TARGET / "native-test/debug" / (TEST["app_name"] + ".app")
CLIENT = APP / "Contents/MacOS/nerveboard-desktop"
PROTOCOL = "NERVBOARD_BUILD_IDENTITY_V1"


def new_run_path():
    """Select a fresh namespace without opening, deleting or reusing any existing profile."""
    return TARGET / "native-runs" / uuid.uuid4().hex


def create_run():
    run = run_path(new_run_path())
    run.mkdir(parents=True, exist_ok=False)
    return run


def run_path(value):
    path = Path(value)
    if (not path.is_absolute() or path.parent != TARGET / "native-runs"
            or path.resolve() != path or TARGET.resolve() != TARGET):
        raise RuntimeError("Explicit unique run directly under this copy's target/native-runs required")
    return path


def output_path(value):
    path = Path(value)
    if not path.is_absolute():
        path = ROOT / path
    if path.resolve() != path or TARGET.resolve() != TARGET:
        raise RuntimeError("Native scenario artifacts must not use redirected paths")
    for root in (TARGET / "native-runs", TARGET / "screens"):
        if path.is_relative_to(root) and len(path.relative_to(root).parts) >= 2:
            return path
    raise RuntimeError("Native scenario artifacts require their own target/native-runs or target/screens namespace")


def pin_client(run):
    """Copy only the checked test bundle binary; keep the pin and manifest for this run."""
    run = run_path(run)
    verify_bundle()
    artifact = run / "artifact"
    artifact.mkdir(exist_ok=False)
    binary = artifact / CLIENT.name
    shutil.copy2(CLIENT, binary)
    verify_binary(binary)
    manifest = dict(TEST, protocol=PROTOCOL, isolated=True, driver=True)
    manifest["sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
    (artifact / "build-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    binary.chmod(0o555)
    (artifact / "build-manifest.json").chmod(0o444)
    return binary


def verify_pinned_client(binary):
    binary = Path(binary)
    run_path(binary.parent.parent)
    if binary.parent.name != "artifact" or binary.name != CLIENT.name:
        raise RuntimeError("Explicit per-run pinned test artifact required; no loose/product fallback")
    manifest_path = binary.parent / "build-manifest.json"
    if binary.resolve() != binary or manifest_path.resolve() != manifest_path:
        raise RuntimeError("Pinned artifact and manifest must not be redirected")
    manifest = json.loads(manifest_path.read_text())
    check_manifest(manifest, driver=True)
    if hashlib.sha256(binary.read_bytes()).hexdigest() != manifest.get("sha256"):
        raise RuntimeError("Pinned test binary changed after manifest creation")
    return verify_binary(binary)


def local_url(value):
    message = "Explicit HTTP loopback IP and non-product test port required"
    try:
        url = urlsplit(value)
        valid = (value.startswith(("http://127.0.0.1:", "http://[::1]:"))
                 and url.scheme == "http" and url.hostname in ("127.0.0.1", "::1")
                 and url.port is not None and url.port not in (0, 80, 8787, 8788)
                 and url.username is None and url.password is None
                 and "?" not in value and "#" not in value
                 and not any(c.isspace() or ord(c) < 32 or 127 <= ord(c) <= 159 for c in value))
    except ValueError:
        raise RuntimeError(message) from None
    if not valid:
        raise RuntimeError(message)
    return value


def profile_path(value, target=TARGET):
    path = Path(value)
    if (not value or not path.is_absolute() or ".." in path.parts
            or target.resolve() != target):
        raise RuntimeError("Explicit non-redirected target/native-runs/<unique>/<client> profile required")
    try:
        relative = path.relative_to(target / "native-runs")
        resolved = path.resolve().relative_to(target / "native-runs")
    except ValueError:
        raise RuntimeError("Test profile must not escape this copy's target") from None
    if len(relative.parts) < 2 or len(resolved.parts) < 2 or path.resolve() != path:
        raise RuntimeError("Test profile requires unique run and client directories")
    return path


def launch_environment(settings, inherited=None, *, mock=None, keychain=False):
    """No inherited bot/proxy/profile selection. Caller supplies every test endpoint/profile."""
    env = dict(os.environ if inherited is None else inherited)
    # Inherit platform/locale essentials, not an ever-growing denylist of secret names.
    safe = {"PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "TZ", "__CF_USER_TEXT_ENCODING"}
    env = {k: v for k, v in env.items() if k in safe or k.startswith("LC_")}
    data = profile_path(settings.get("NERVEBOARD_DATA_DIR", ""))
    server = local_url(settings.get("NERVEBOARD_SERVER_URL", ""))
    # A scenario cannot smuggle provider credentials or capabilities via **settings.
    allowed = {"NERVEBOARD_DATA_DIR", "NERVEBOARD_SERVER_URL", "GPUI_KIT_DRIVER", "GPUI_KIT_DRIVER_SIZE"}
    if set(settings) - allowed:
        raise RuntimeError("Unsupported native launch setting; use explicit local mock configuration")
    env.update(settings, NERVEBOARD_DATA_DIR=str(data), NERVEBOARD_SERVER_URL=server,
               NERVEBOARD_TEST_SYNTHETIC="1", NO_PROXY="127.0.0.1,::1", no_proxy="127.0.0.1,::1")
    if mock is not None:
        if set(mock) != {"url", "model", "key"} or not mock["model"].strip():
            raise RuntimeError("Explicit local mock URL/model/synthetic key required")
        local_url(mock["url"])
        if not mock["key"].startswith("nervboard-test-") or len(mock["key"]) <= len("nervboard-test-"):
            raise RuntimeError("Only explicit synthetic mock keys are allowed")
        env["NERVEBOARD_TEST_NERVBOT"] = "local-mock"
        if not keychain:
            env.update(NERVBOT_BASE_URL=mock["url"], NERVBOT_MODEL=mock["model"], NERVBOT_API_KEY=mock["key"])
    if keychain:
        if mock is None:
            raise RuntimeError("Test Keychain requires explicit synthetic local mock identity")
        env["NERVEBOARD_TEST_KEYCHAIN"] = "synthetic-local"
    return env


def check_manifest(actual, *, isolated=True, driver=False):
    expected = IDENTITIES["test" if isolated else "product"]
    if (actual.get("protocol") != PROTOCOL or actual.get("isolated") is not isolated
            or any(actual.get(k) != v for k, v in expected.items())
            or (driver and actual.get("driver") is not True)):
        raise RuntimeError("Build identity mismatch; no fallback to a product app/service")


def verify_binary(binary=CLIENT, *, isolated=True, driver=True):
    binary = Path(binary)
    # Older binaries ignore unknown CLI args and start GPUI. Check the handshake marker BEFORE exec.
    if not binary.is_absolute() or binary.is_symlink() or not binary.is_file():
        raise RuntimeError("Explicit built test binary missing; run scripts/package-macos.sh --test-identity")
    try:
        binary.resolve().relative_to(TARGET)
    except ValueError:
        raise RuntimeError("Native binaries must be inside this copy's target") from None
    if PROTOCOL.encode() not in binary.read_bytes():
        raise RuntimeError("Binary lacks safe identity handshake; refusing to execute it")
    result = subprocess.run([str(binary), "--print-build-identity"], check=True, capture_output=True,
                            text=True, timeout=10, env={"PATH": os.defpath})
    check_manifest(json.loads(result.stdout), isolated=isolated, driver=driver)
    return binary


def render_plist(version, *, isolated):
    info = plistlib.loads((ROOT / "packaging/macos/Info.plist").read_bytes())
    selected = IDENTITIES["test" if isolated else "product"]
    info.update(CFBundleIdentifier=selected["bundle_id"], CFBundleName=selected["app_name"],
                CFBundleDisplayName=selected["app_name"], CFBundleVersion=version,
                CFBundleShortVersionString=version)
    return plistlib.dumps(info)


def verify_bundle(app=APP):
    app = Path(app)
    if not app.is_absolute() or app != APP or app.is_symlink() or not app.is_dir():
        raise RuntimeError("Explicit isolated test bundle missing; no app-name/product fallback")
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    for key, expected in {"CFBundleIdentifier": TEST["bundle_id"], "CFBundleName": TEST["app_name"],
                          "CFBundleDisplayName": TEST["app_name"], "CFBundleExecutable": "nerveboard-desktop"}.items():
        if info.get(key) != expected:
            raise RuntimeError("Test bundle manifest mismatch")
    verify_binary(app / "Contents/MacOS/nerveboard-desktop")
    return app


def legacy_keychain_refusal(*_args, **_kwargs):
    raise RuntimeError("Native Keychain runtime is disabled pending isolated vault support and explicit authorization")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("name", "plist", "verify"))
    parser.add_argument("--test-identity", action="store_true")
    parser.add_argument("--version")
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if args.action == "name":
        print(IDENTITIES["test" if args.test_identity else "product"]["app_name"])
    elif args.action == "plist":
        if not args.version:
            parser.error("--version required")
        import sys
        sys.stdout.buffer.write(render_plist(args.version, isolated=args.test_identity))
    else:
        if not args.binary:
            parser.error("--binary required")
        verify_binary(args.binary, isolated=args.test_identity, driver=False)


if __name__ == "__main__":
    main()
