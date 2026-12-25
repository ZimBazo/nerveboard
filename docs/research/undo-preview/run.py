"""Run the block tests against a disposable, patched copy of y-octo."""

from pathlib import Path
import shutil
import subprocess
import tempfile


here = Path(__file__).resolve().parent
root = here.parents[2]
with tempfile.TemporaryDirectory(prefix="nervboard-preview-") as directory:
    work = Path(directory)
    for crate in ("core", "sync"):
        shutil.copytree(root / "crates" / crate, work / "crates" / crate)
    shutil.copytree(root / "vendor/y-octo", work / "vendor/y-octo")
    shutil.copyfile(root / "Cargo.lock", work / "Cargo.lock")
    manifest = (root / "Cargo.toml").read_text().replace('"crates/*", "apps/*"', '"crates/*"')
    (work / "Cargo.toml").write_text(manifest)

    def run(*args):
        subprocess.run(args, cwd=work, check=True)

    run("git", "apply", here / "editor.patch")
    test = ["cargo", "test", "--offline", "--release", "-p", "nerveboard-sync", "--test", "blocks"]
    run(*test, "limits::", "--", "--include-ignored", "--nocapture", "--test-threads=1")

    # Comparing every packet adds an extra trial. Keep it outside the benchmark.
    run("git", "apply", here / "audit.patch")
    run(*test, "--", "--test-threads=1")
    run(*test, "randomized_histories", "--", "--ignored")
