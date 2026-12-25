"""Build a sealed, self-contained sum library and run the generated X consumer."""
import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile

from pathlib import Path

from demo import HERE, ROOT, WIN, TARGET, X, run


def main(mode):
    d = Path(tempfile.mkdtemp(dir=ROOT / "target", prefix="bound-"))
    print(d, flush=True)
    abi = ROOT / "spec/abi-examples"
    example = HERE / "example"
    lib = d / ("sum.dll" if WIN else "sum.so")
    if WIN:
        run("cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/c",
            example / "bound.c", cwd=d)
        run("link.exe", "/nologo", "/dll", "/noentry", "/nodefaultlib",
            "/export:abi_sum", "/out:sum.dll", "bound.obj", cwd=d)
    else:
        run("cc", "-std=c11", "-fPIC", "-shared", "-nostdlib", "-o", lib,
            example / "bound.c", cwd=d)
    digest = hashlib.sha256(lib.read_bytes()).hexdigest()
    for side in ("request", "offer"):
        spec = json.loads((abi / ("sum-" + side + ".json")).read_bytes())
        spec.update(target=TARGET, artifact=digest, isolation=mode)
        (d / (side + ".json")).write_text(json.dumps(spec), encoding="utf-8")
    out = d / "binding"
    summary = json.loads(subprocess.check_output([
        sys.executable, "-B", HERE / "bind.py", abi / "sum.json",
        d / "request.json", d / "offer.json", lib, example / "bound.h",
        "--target", TARGET, "--x", X, "--module", "mathlib", "--out", out]))
    print(summary, flush=True)
    with (out / "mathlib.x").open("ab") as f:
        f.write((example / "bound.x.in").read_bytes())
    run(X, "build", out / "mathlib.x", "--offline", "--out", d / "images")
    exe = link_host(d, example, example / "bound.rs")
    # Local fixture only. Deployment obtains approval independently.
    run(exe, summary["binding"], mode, d / "images/mathlib.Example.xs")


def link_host(d, example, main_rs):
    out = d / "binding"
    if WIN:
        run("cl.exe", "/nologo", "/std:c11", "/MD", "/W4", "/WX",
            "/c", "/I" + str(example), "adapter.c", cwd=out)
        run("lib.exe", "/nologo", "/out:bound.lib", "adapter.obj", cwd=out)
    else:
        run("cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic",
            "-c", "-I", example, "adapter.c", cwd=out)
        run("ar", "rcs", "libbound.a", "adapter.o", cwd=out)
    shutil.copyfile(main_rs, out / "main.rs")
    # Every temporary build shares Cargo dependencies, never a binary target.
    binary = "bound_" + d.name.removeprefix("bound-").replace("-", "_")
    (d / "Cargo.toml").write_text("""[workspace]
[package]
name = "bound_example"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "bound_example"
path = "binding/main.rs"
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {path = "../../runtime/core"}
x_agent = {path = "../../runtime/agent"}
""".replace("bound_example", binary), encoding="utf-8")
    shutil.copyfile(ROOT / "Cargo.lock", d / "Cargo.lock")
    run("cargo", "rustc", "--manifest-path", d / "Cargo.toml",
        "--offline", "--target-dir", ROOT / "target", "--",
        "-Lnative=" + str(out), "-lstatic=bound")
    name = binary + (".exe" if WIN else "")
    exe = out / name
    shutil.copy2(ROOT / "target/debug" / name, exe)
    return exe


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", choices=["trusted", "worker"])
    main(p.parse_args().mode)
