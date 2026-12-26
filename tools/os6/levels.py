"""Build the local L25 level meter. No arguments only list Windows input names."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "target"


def build():
    TARGET.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="l25-", dir=TARGET) as tmp:
        work = Path(tmp)
        shutil.copyfile(ROOT / "Cargo.lock", work / "Cargo.lock")
        shutil.copyfile(Path(__file__).with_suffix(".rs"), work / "levels.rs")
        (work / "Cargo.toml").write_text("""
[workspace]
[package]
name = "l25_levels"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "l25_levels"
path = "levels.rs"
[target.'cfg(windows)'.dependencies]
x_mic = { path = "../../runtime/mic" }
""", encoding="ascii")
        subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", TARGET],
                       cwd=work, check=True, timeout=300)


if __name__ == "__main__":
    build()
    exe = "l25_levels.exe" if sys.platform == "win32" else "l25_levels"
    sys.exit(subprocess.run([TARGET / "debug" / exe, *sys.argv[1:]],
                            stdin=subprocess.DEVNULL, timeout=12).returncode)
