"""Run the L14 host on a disposable PTY or a new hidden Windows console."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
WIN = os.name == "nt"
EXT = ".exe" if WIN else ""


def build(d, unit, *, files=False):
    x = ROOT / "target/debug" / ("x" + EXT)
    shutil.copyfile(HERE / (unit + ".x"), d / (unit + ".x"))
    subprocess.run([x, "build", unit + ".x", "--offline", "--out", "."], cwd=d, check=True, timeout=30)
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    shutil.copyfile(HERE / (unit + ".rs"), d / "main.rs")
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
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {{path = "../../runtime/core"}}
x_agent = {{path = "../../runtime/agent"}}
serde_json = "1"
libc = "0.2"
""", encoding="ascii")
    if files:
        with (d / "Cargo.toml").open("a", encoding="ascii") as manifest:
            manifest.write('x_files = {path = "../../runtime/files"}\n')
    subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", ROOT / "target"],
                   cwd=d, check=True, timeout=900)
    return ROOT / "target/debug" / (name + EXT)


def observe(d):
    exe = build(d, "streams")
    def run(mode, **options):
        return json.loads(subprocess.check_output([exe, mode], cwd=d, timeout=20, **options))
    report = run("pipes", stdin=subprocess.DEVNULL)
    if WIN:
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        terminal = run("private-terminal", stdin=subprocess.DEVNULL,
                       creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup)
    else:
        import pty
        master, slave = pty.openpty()
        try:
            terminal = run("private-terminal", stdin=slave)
        finally:
            os.close(slave)
            os.close(master)
    zones = [json.loads(subprocess.check_output([exe, "zone", str(n)], cwd=d,
                                               stdin=subprocess.DEVNULL, timeout=20)) for n in range(3)]
    result = dict(**report, **terminal, zones=zones)
    if zones != [{"ok": n} for n in range(3)]:
        raise ValueError(result)
    return result


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="streams-") as tmp:
        print(json.dumps(observe(Path(tmp))))
