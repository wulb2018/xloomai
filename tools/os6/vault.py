"""Disposable stores. Optional Linux cross-UID checks use a private tmpfs."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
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
    if "--identities" in sys.argv:
        if not sys.platform.startswith("linux") or os.geteuid() != 0:
            raise RuntimeError("requires a Linux isolation host with setpriv and bwrap")
        # Only this probe, read-only runtime libraries and an empty tmpfs are visible.
        script = """
set -eu
mkdir -m 700 first second
chown 65534:65534 first
chown 65533:65533 second
owner() {
    HOME=/work/first setpriv --no-new-privs --clear-groups --reuid=65534 --regid=65534 /probe "$1"
}
code=0
owner stage || code=$?
test "$code" = 73
install -m 600 -o 65533 -g 65533 first/journal second/copy
HOME=/work/second setpriv --no-new-privs --clear-groups --reuid=65533 --regid=65533 /probe foreign
owner resume
"""
        subprocess.run(["bwrap", "--die-with-parent", "--unshare-net", "--unshare-pid",
                        "--unshare-ipc", "--unshare-uts", "--clearenv", "--setenv", "PATH", "/usr/bin",
                        "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib",
                        "--symlink", "usr/lib64", "/lib64", "--dev", "/dev", "--proc", "/proc",
                        "--ro-bind", exe, "/probe", "--tmpfs", "/work", "--chdir", "/work",
                        "/usr/bin/sh", "-ec", script], check=True, timeout=30, stdin=subprocess.DEVNULL)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="vault-") as tmp:
        observe(Path(tmp))
