"""No system credential store. Use two disposable in-memory adapters."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def observe(d):
    name = d.name.replace("-", "_")
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    shutil.copyfile(HERE / "vault.rs", d / "vault.rs")
    (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "{name}"
path = "vault.rs"
[dependencies]
x_keys = {{path = "../../runtime/keys"}}
""", encoding="ascii")
    subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", ROOT / "target"],
                   cwd=d, check=True, timeout=900)
    env = os.environ.copy()
    for k in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(k, None)
    exe = ROOT / "target/debug" / (name + (".exe" if os.name == "nt" else ""))
    subprocess.run([exe], cwd=d, env=env, stdin=subprocess.DEVNULL, timeout=20, check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="vault-") as tmp:
        observe(Path(tmp))
