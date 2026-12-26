"""Exercise Launcher in private directories with locally built, disposable packages."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import time
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
EXT = ".exe" if os.name == "nt" else ""


def prepare(d):
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.asymmetric import ec, utils
    from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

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


def terminate_after_step(d, command, env):
    marker = d / "completed"
    step = command[1]
    with subprocess.Popen(command, cwd=d, env=env, stdin=subprocess.DEVNULL) as child:
        try:
            deadline = time.monotonic() + 30
            while child.poll() is None and time.monotonic() < deadline:
                if marker.exists() and marker.read_bytes() == step.encode("ascii"):
                    break
                time.sleep(0.01)
            else:
                raise RuntimeError("missing phase acknowledgement", step, child.poll())
        finally:
            child.kill()
            child.wait(timeout=10)
        if child.returncode != (1 if EXT else -9):
            raise RuntimeError("unexpected exit", step, child.returncode)
    marker.unlink()


def exercise(d, exe):
    env = os.environ.copy()
    env["PATH"] = os.path.join(os.environ["SystemRoot"], "System32") if EXT else "/usr/bin:/bin"
    for case in ("normal", "interrupt", "abrupt"):
        root = d / case
        root.mkdir()
        (root / "user.data").write_bytes(b"private")

        def run(step):
            if case == "abrupt":
                return terminate_after_step(d, [exe, step, case], env)
            p = subprocess.run([exe, step, case], cwd=d, timeout=30, env=env,
                               stdin=subprocess.DEVNULL)
            if p.returncode != (73 if step == "interrupt" else 0):
                raise RuntimeError(case, step, p.returncode)

        for step in ("install", "offer", "confirm", "stage", "backup", "convert"):
            run(step)
        if case != "interrupt":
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
    print("rollback, interrupted activation and 11 forced exits recovered, all uninstalled")


def payload():
    return ("publisher", "old" + EXT, "new" + EXT, "old.pkg", "new.pkg", "launcher" + EXT)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--export", type=Path, help="create a self-contained Python archive")
    mode.add_argument("--run", action="store_true", help="run this trusted archive offline")
    args = parser.parse_args()
    if args.run:
        with tempfile.TemporaryDirectory(dir=HERE.parent, prefix="run-") as tmp:
            d = Path(tmp)
            with zipfile.ZipFile(HERE) as archive:
                for name in payload():
                    (d / name).write_bytes(archive.read(name))
            exe = d / ("launcher" + EXT)
            exe.chmod(0o700)
            exercise(d, exe)
        return
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="slot-") as tmp:
        d = Path(tmp)
        exe = prepare(d)
        if args.export:
            with zipfile.ZipFile(args.export, "x", compression=zipfile.ZIP_DEFLATED) as archive:
                archive.write(__file__, "__main__.py")
                for name in payload():
                    archive.write(exe if name == "launcher" + EXT else d / name, name)
            print(hashlib.sha256(args.export.read_bytes()).hexdigest(), args.export)
        else:
            exercise(d, exe)


if __name__ == "__main__":
    main()
