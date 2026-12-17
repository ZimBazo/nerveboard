"""Shared GPUI driver for signed test bundles launched by macOS."""
import mmap
import os
import shutil
import subprocess
import tempfile
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path

switch = import_module("native-server-switch")
smoke = switch.smoke


@contextmanager
def bundle():
    """Launch a signed test bundle through Launch Services, with an isolated data directory."""
    # Packaging replaces the debug executable with one without the stdin driver.
    with smoke.CLIENT.open("rb") as binary, mmap.mmap(binary.fileno(), 0, access=mmap.ACCESS_READ) as image:
        if image.find(b"GPUI_KIT_DRIVER") < 0:
            raise RuntimeError("Build nerveboard-desktop with --features native-tests before launching the bundle")
    with tempfile.TemporaryDirectory() as root:
        app = Path(root) / "Nervboard.app"
        mac = app / "Contents/MacOS"
        mac.mkdir(parents=True)
        shutil.copy2(smoke.CLIENT, mac / smoke.CLIENT.name)
        info = (smoke.ROOT / "packaging/macos/Info.plist").read_text()
        (app / "Contents/Info.plist").write_text(info.replace("@VERSION@", "0.1.0"))
        subprocess.run(["codesign", "--sign", "-", app], check=True)
        yield app


@contextmanager
def desktop(data, screens, app):
    if not app:
        with switch.desktop(data, screens, smoke.PASSWORD) as ui:
            yield ui
        return
    with tempfile.TemporaryDirectory() as pipes:
        req, res = Path(pipes) / "in", Path(pipes) / "out"
        os.mkfifo(req)
        os.mkfifo(res)
        with os.fdopen(os.open(req, os.O_RDWR), "w") as writer, os.fdopen(os.open(res, os.O_RDWR), "r") as reader:
            command = ["open", "-n", "-g", "-W", "--stdin", req, "--stdout", res,
                       "--env", f"NERVEBOARD_DATA_DIR={data}", "--env", "NO_PROXY=127.0.0.1",
                       "--env", "GPUI_KIT_DRIVER=stdin", "--env", "GPUI_KIT_DRIVER_SIZE=1280x800", app]
            proc = subprocess.Popen(command)
            proc.stdin, proc.stdout = writer, reader
            try:
                ui = switch.duo.Window(proc, screens, "bundle", smoke.EMAIL, smoke.PASSWORD)
                yield ui
            finally:
                print("quit", file=writer, flush=True)
                proc.wait(timeout=15)


