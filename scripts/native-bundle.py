"""Shared GPUI driver for signed test bundles launched by macOS."""
import os
import subprocess
import tempfile
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path
import native_identity as identity

switch = import_module("native-server-switch")
smoke = switch.smoke


@contextmanager
def bundle():
    """Only the explicitly packaged test app; never manufacture a product-identity bundle."""
    yield identity.verify_bundle()


@contextmanager
def desktop(data, screens, app, *, server=None, mock=None, keychain=False):
    if mock is not None or keychain:
        raise RuntimeError("NervBot is unavailable via Launch Services")
    if not app:
        raise RuntimeError("Explicit isolated test bundle required; legacy direct launch awaits B6.3b")
    env = identity.launch_environment({"NERVEBOARD_DATA_DIR": str(data),
                                      "NERVEBOARD_SERVER_URL": server or "",
                                      "GPUI_KIT_DRIVER": "stdin", "GPUI_KIT_DRIVER_SIZE": "1280x800"})
    app = identity.verify_bundle(app)
    with tempfile.TemporaryDirectory(prefix="bundle-pipes-", dir=identity.TARGET) as pipes:
        req, res = Path(pipes) / "in", Path(pipes) / "out"
        os.mkfifo(req)
        os.mkfifo(res)
        with os.fdopen(os.open(req, os.O_RDWR), "w") as writer, os.fdopen(os.open(res, os.O_RDWR), "r") as reader:
            # Exact absolute path, not -a/-b/name lookup. Clear inherited Launch Services bot flags too.
            command = ["/usr/bin/open", "-n", "-g", "-W", "--stdin", req, "--stdout", res]
            for key in ("NERVBOT_BASE_URL", "NERVBOT_MODEL", "NERVBOT_API_KEY", "NERVEBOARD_TEST_NERVBOT",
                        "NERVEBOARD_TEST_KEYCHAIN", "NERVEBOARD_MODS_DIR", "GPUI_KIT_DRIVER_FOREGROUND",
                        "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
                command.extend(["--env", f"{key}={env.get(key, '')}"])
            for key in ("NERVEBOARD_DATA_DIR", "NERVEBOARD_SERVER_URL", "NERVEBOARD_TEST_SYNTHETIC",
                        "NO_PROXY", "no_proxy", "GPUI_KIT_DRIVER", "GPUI_KIT_DRIVER_SIZE"):
                command.extend(["--env", f"{key}={env[key]}"])
            command.append(str(app))
            proc = subprocess.Popen(command, env=env)
            proc.stdin, proc.stdout = writer, reader
            try:
                ui = switch.duo.Window(proc, screens, "bundle", smoke.EMAIL, smoke.PASSWORD)
                yield ui
            finally:
                print("quit", file=writer, flush=True)
                proc.wait(timeout=15)


