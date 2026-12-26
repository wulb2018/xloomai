"""Exercise Launcher in private directories with locally built, disposable packages."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, utils
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
EXT = ".exe" if os.name == "nt" else ""


def prepare(d):
    shutil.copyfile(HERE / "slots.rs", d / "slots.rs")
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    name = d.name.replace("-", "_")
    (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "{name}"
path = "slots.rs"
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {{path = "../../runtime/core"}}
anyhow = "1"
serde_json = "1"
""", encoding="ascii")
    subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", ROOT / "target"],
                   cwd=d, check=True, timeout=900)
    exe = ROOT / "target/debug" / (name + EXT)
    key = ec.generate_private_key(ec.SECP256R1())
    pub = key.public_key().public_bytes(Encoding.X962, PublicFormat.UncompressedPoint)
    (d / "publisher").write_bytes(pub[1:])
    for version in ("old", "new"):
        (d / "main.rs").write_text('fn main(){println!("' + version + '");}', encoding="ascii")
        subprocess.run(["rustc", "-C", "strip=symbols", "main.rs", "-o", version + EXT],
                       cwd=d, check=True, timeout=90)
        data = (d / (version + EXT)).read_bytes()
        imports = json.loads(subprocess.check_output([exe, "imports", version + EXT],
                                                    cwd=d, timeout=15))
        entry = "probe" + EXT
        manifest = dict(format=1, product="private", version=version, bundle="application",
                        target="windows_x64" if EXT else "linux_x64", entry=entry,
                        files=[dict(name=entry, kind="executable", packed=len(data),
                                    expanded=len(data), digest=list(hashlib.sha256(data).digest()))],
                        dependencies=[dict(provided=dict(name=i, version="fixture")) for i in imports])
        header = json.dumps(manifest).encode()
        message = b"XLOOM-RELEASE" + bytes([1]) + struct.pack("<I", len(header)) + header
        sig = utils.decode_dss_signature(key.sign(message, ec.ECDSA(hashes.SHA256())))
        (d / (version + ".pkg")).write_bytes(message + b"".join(i.to_bytes(32, "big") for i in sig) + data)
    return exe


def exercise(d):
    exe = prepare(d)
    env = os.environ.copy()
    env["PATH"] = os.path.join(os.environ["SystemRoot"], "System32") if EXT else "/usr/bin:/bin"
    for case in ("normal", "interrupt"):
        root = d / case
        root.mkdir()
        (root / "user.data").write_bytes(b"private")

        def run(step):
            p = subprocess.run([exe, step, case], cwd=d, timeout=30, env=env,
                               stdin=subprocess.DEVNULL)
            if p.returncode != (73 if step == "interrupt" else 0):
                raise RuntimeError(case, step, p.returncode)

        for step in ("install", "offer", "confirm", "stage", "backup", "convert"):
            run(step)
        if case == "normal":
            for step in ("switch", "healthy", "commit"):
                run(step)
        else:
            run("interrupt")
        run("restore")
        run("uninstall")
        if (root / "user.data").read_bytes() != b"private":
            raise RuntimeError("lost fixture")
        if (d / (case + ".switches")).read_text() != "newold":
            raise RuntimeError("unexpected switch replay")
    print("committed rollback and interrupted activation recovered, both uninstalled")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="slot-") as tmp:
        exercise(Path(tmp))
