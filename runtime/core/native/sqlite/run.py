"""Run only the real X11 client against the private system provider."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SPEC = ROOT / "spec/abi-examples/sqlite"
X = ROOT / "target/debug" / ("x.exe" if os.name == "nt" else "x")


def main():
    api = (SPEC / "api.x").read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(api).hexdigest() != "fc19c5971efd8ed9b51062f9d06115a218007c4e2b3d1e6359bb304ec6479ac0":
        sys.exit("Review the provider against the updated contract first")
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="memory-") as tmp:
        d = Path(tmp)
        package = d / "package"
        package.mkdir()
        for file in ("x.pack", "api.x", "client.x"):
            shutil.copyfile(SPEC / file, package / file)
        for op in ("lower", "build"):
            subprocess.run([X, op, package, "--out", d], cwd=d, check=True)
        shutil.copyfile(HERE / "host.rs", d / "host.rs")
        shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
        (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "{d.name}"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "{d.name}"
path = "host.rs"
[profile.dev]
panic = "abort"
[dependencies]
x_agent = {{path = "../../runtime/agent"}}
x_runtime = {{path = "../../runtime/core"}}
""", encoding="utf8")
        subprocess.run(["cargo", "run", "--offline", "--target-dir", ROOT / "target"], cwd=d,
                       env=dict(os.environ, PYTHON=sys.executable, PROVIDER=str(HERE / "provider.py")),
                       check=True)


if __name__ == "__main__":
    main()
