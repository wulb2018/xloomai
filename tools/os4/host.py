"""Compile a local X image and its observation host. No package downloads."""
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


def build(d, unit, source=None, *, host_dir=HERE):
    x = ROOT / "target/debug" / ("x" + EXT)
    source = source or HERE / (unit + ".x")
    if source.is_dir():
        shutil.copytree(source, d / "sample", ignore=shutil.ignore_patterns("x.lock"))
        source = d / "sample"
    else:
        source = Path(shutil.copyfile(source, d / source.name))
    subprocess.run([x, "build", source, "--offline", "--out", "."], cwd=d, check=True, timeout=40)
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    for file in ("support.rs", unit + ".rs"):
        shutil.copyfile((HERE if file == "support.rs" else host_dir) / file, d / file)
    name = d.name.replace("-", "_")
    (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "{name}"
path = "{unit}.rs"
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {{path = "../../runtime/core"}}
x_agent = {{path = "../../runtime/agent"}}
x_files = {{path = "../../runtime/files"}}
serde_json = "1"
libc = "0.2"
native-tls = "0.2"
""", encoding="ascii")
    subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", ROOT / "target"],
                   cwd=d, check=True, timeout=900)
    return ROOT / "target/debug" / (name + EXT)


def measure(unit, observe):
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix=unit + "-") as tmp:
        print(json.dumps(observe(Path(tmp)), ensure_ascii=True))
