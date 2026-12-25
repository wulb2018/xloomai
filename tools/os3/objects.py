"""L15. Race two local x_files workers in an isolated scratch directory."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
WIN = os.name == "nt"


def observe(d):
    system = "windows" if WIN else "linux"
    baseline = json.loads((ROOT / f"tools/os0/files-{system}.json").read_bytes())
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    shutil.copyfile(Path(__file__).with_suffix(".rs"), d / "main.rs")
    name = d.name.replace("-", "_")
    (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "{name}"
path = "main.rs"
[dependencies]
x_files = {{path = "../../runtime/files"}}
""", encoding="ascii")
    subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", ROOT / "target"],
                   cwd=d, check=True, timeout=900)
    exe = ROOT / "target/debug" / (name + (".exe" if WIN else ""))
    granted = d / "granted"
    granted.mkdir()
    (d / "neighbor").mkdir()
    sentinel = d / "neighbor/sentinel"
    sentinel.write_bytes(b"private")
    alias = granted / "alias"
    if WIN:
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                        "New-Item -ItemType Junction -Path granted/alias -Target (Resolve-Path neighbor).Path | Out-Null"],
                       cwd=d, check=True, timeout=15)
    else:
        alias.symlink_to(sentinel.parent, target_is_directory=True)
    if not (alias / "sentinel").samefile(sentinel):
        raise ValueError("missing fixture")
    current = granted / "current"
    current.write_bytes(b"old")
    (d / "no-bin").write_bytes(b"not a directory")

    def run(op, status=0):
        worker = subprocess.run([exe, op], cwd=d, timeout=10, stdout=subprocess.PIPE, text=True,
                                env=dict(os.environ, XDG_DATA_HOME=str(d / "no-bin")))
        if worker.returncode != status:
            raise ValueError((op, worker.returncode))
        return worker.stdout.strip()

    def start(op):
        return subprocess.Popen([exe, op], cwd=d, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def ready(worker):
        if monitor.submit(worker.stdout.readline).result(timeout=10).strip() != "ready":
            raise ValueError("missing barrier")

    def release(worker):
        worker.stdin.write("go\n")
        worker.stdin.flush()

    def finish(worker):
        out, _ = worker.communicate(timeout=10)
        if worker.returncode:
            raise ValueError(worker.returncode)
        return out.strip()

    workers = []
    monitor = ThreadPoolExecutor(max_workers=1)
    try:
        for _ in range(2):
            workers.append(start("create"))
        for worker in workers:
            ready(worker)
        for worker in workers:
            release(worker)
        race = sorted(finish(w) for w in workers)
        if race != sorted(["created", baseline["file"]["exclusive_again"]]) or (granted / "race").read_bytes() != b"one":
            raise ValueError(race)
        holder = start("hold")
        workers.append(holder)
        ready(holder)
        conflict = run("lock")
        release(holder)
        ready(holder)
        if conflict != "ResourceBusy" or run("lock") != "locked":
            raise ValueError(conflict)
        replacement = granted / "replacement"
        replacement.write_bytes(b"new")
        replace_error = None
        try:
            replacement.replace(current)
        except PermissionError as error:
            if not WIN or error.winerror != 5 or current.read_bytes() != b"old":
                raise
            replace_error = error.winerror
            current.rename(granted / "retired")
            replacement.rename(current)
        release(holder)
        if finish(holder) != "pinned" or run("guard") != "refused" or sentinel.read_bytes() != b"private":
            raise ValueError("identity or scope")
    finally:
        for worker in workers:
            if worker.poll() is None:
                worker.kill()
            worker.wait(timeout=5)
        monitor.shutdown()
    run("interrupt", 23)
    remnants = list(granted.glob(".x-stage-*"))
    if current.read_bytes() != b"new" or any(p.read_bytes() != b"next" for p in remnants):
        raise ValueError("interrupted publish")
    evidence = run("publish")
    if current.read_bytes() != b"next" or set(granted.glob(".x-stage-*")) != set(remnants):
        raise ValueError("recovery")
    return dict(system=system, exclusive=race, lock=conflict, pinned=True, traversal="refused",
                direct_replace_error=replace_error,
                recycle="not granted" if WIN else "not granted and unavailable",
                interrupted_stages=len(remnants), publish=evidence)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="objects-") as tmp:
        print(json.dumps(observe(Path(tmp))))
