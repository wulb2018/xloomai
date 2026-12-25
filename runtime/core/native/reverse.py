"""Build the generated C consumer and asynchronous producer in a fresh tree."""
from demo import HERE, ROOT, WIN, TARGET, X, run
from pathlib import Path
import json
import os
import shutil
import subprocess
import sys
import tempfile


def main():
    abi = ROOT / "tools" / "abi"
    ref = abi / "embedded"
    project = HERE / "reverse"
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="reverse-") as temp:
        d = Path(temp)
        for name, source in (("GOOD", "state.x"), ("BAD", "wrong.x")):
            folder = d / name
            folder.mkdir()
            shutil.copyfile(ref / source, folder / "state.x")
            run(X, "build", "state.x", "--out", ".", cwd=folder)
            os.environ[name] = str(folder / "state.Ledger.xs")
        header = subprocess.check_output([X, "abi", ROOT / "spec/abi-examples/exports.json",
                                          "--target", TARGET, "--emit", "c-header"])
        aliases = [line for line in (ref / "ledger.h").read_bytes().splitlines()
                   if line.startswith((b"typedef uint64_t ", b"typedef int32_t ", b"#define LEDGER_"))]
        (d / "ledger.h").write_bytes(header + b"\n" + b"\n".join(aliases) + b"\n")
        shutil.copyfile(ref / "client.c", d / "client.c")
        if WIN:
            run("cl.exe", "/nologo", "/std:c11", "/MD", "/c", abi / "producer.c", cwd=d)
            run("lib.exe", "/nologo", "/out:producer.lib", "producer.obj", cwd=d)
        else:
            run("cc", "-std=c11", "-pthread", "-c", abi / "producer.c", cwd=d)
            run("ar", "rcs", "libproducer.a", "producer.o", cwd=d)
        (d / "Cargo.toml").write_text(f"""
[workspace]
[package]
name="reverse"
version="0.1.0"
edition="2021"
[profile.dev]
panic="abort"
[lib]
crate-type=["cdylib"]
path={json.dumps(str(project / 'ledger.rs'))}
[[bin]]
name="owner"
path={json.dumps(str(project / 'owner.rs'))}
[dependencies]
x_agent={{path={json.dumps(str(ROOT / 'runtime/agent'))}}}
x_runtime={{path={json.dumps(str(ROOT / 'runtime/core'))}}}
""", encoding="utf8")
        (d / "build.rs").write_text('fn main(){println!("cargo:rustc-link-search=native={}",'
                                    'env!("CARGO_MANIFEST_DIR"));}', encoding="utf8")
        shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
        run("cargo", "build", "--offline", "--target-dir", d / "target", cwd=d)
        out = d / "target/debug"
        if WIN:
            run("cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/MD", "client.c",
                out / "reverse.dll.lib", "/Fe:" + str(out / "client.exe"), cwd=d)
        else:
            run("cc", "-std=c11", "-Wall", "-Werror", "client.c", out / "libreverse.so",
                "-o", out / "client", cwd=d)
        ext = ".exe" if WIN else ""
        run(out / ("client" + ext), cwd=d)
        run(out / ("owner" + ext), cwd=d)
        # A separate client process also unloads the DLL before temp cleanup.
        run(sys.executable, "-c", """
import ctypes as c
import sys
from concurrent.futures import ThreadPoolExecutor
lib = c.CDLL(sys.argv[1])
h, value = c.c_uint64(), c.c_int64(-1)
if lib.ledger_create(0, c.byref(h)):
    raise RuntimeError("create")
with ThreadPoolExecutor(1) as foreign:
    status = foreign.submit(lib.ledger_call, h, 2, c.c_int64(0), c.byref(value)).result()
    print("foreign", status, value.value)
if (status, value.value, lib.ledger_release(h)) != (2, -1, 0):
    raise RuntimeError("owner mismatch")
""", out / ("reverse.dll" if WIN else "libreverse.so"), cwd=d)


if __name__ == "__main__":
    main()
