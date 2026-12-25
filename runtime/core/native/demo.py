"""Build the synchronous example in a fresh directory under target/."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
WIN = os.name == "nt"
TARGET = "x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"
X = ROOT / "target" / "debug" / ("x.exe" if WIN else "x")


def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)


def main():
    examples = ROOT / "spec" / "abi-examples"
    spec = json.loads((examples / "functions.json").read_bytes())
    spec["functions"] += json.loads((examples / "sum.json").read_bytes())["functions"]
    project = Path(tempfile.mkdtemp(dir=ROOT / "target", prefix="native-"))
    print(project, flush=True)
    declaration = project / "functions.json"
    declaration.write_text(json.dumps(spec), encoding="utf-8")
    d = project / "generated"
    run(sys.executable, HERE / "generate.py", declaration, "--x", X,
        "--module", "sample", "--header", "sample.h", "--target", TARGET, "--out", d)
    for f in ("sample.h", "sample.c", "main.rs"):
        shutil.copyfile(HERE / "example" / f, d / f)
    with (d / "sample.x").open("ab") as out:
        out.write(b"\n" + (HERE / "example" / "caller.x.in").read_bytes())
    run(X, "build", d / "sample.x", "--offline", "--out", project / "images")
    abi = ROOT / "tools" / "abi"
    sources = ("adapter.c", "sample.c", abi / "reference.c")
    if WIN:
        run("cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/TC", "/MD", "/c",
            "/I" + str(abi), *sources, cwd=d)
        run("lib.exe", "/nologo", "/out:sample.lib", "adapter.obj", "sample.obj",
            "reference.obj", cwd=d)
    else:
        run("cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-c",
            "-I" + str(abi), *sources, cwd=d)
        run("ar", "rcs", "libsample.a", "adapter.o", "sample.o", "reference.o", cwd=d)
    binary = "sample_native_" + project.name.removeprefix("native-")
    (project / "Cargo.toml").write_text("""[workspace]
[package]
name = "sample_native_host"
version = "0.1.0"
edition = "2021"
[[bin]]
name = "sample_native_host"
path = "generated/main.rs"
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {path = "../../runtime/core"}
x_agent = {path = "../../runtime/agent"}
""".replace("sample_native_host", binary), encoding="utf-8")
    shutil.copyfile(ROOT / "Cargo.lock", project / "Cargo.lock")
    # Reuse cached workspace dependencies.
    run("cargo", "rustc", "--offline", "--manifest-path", project / "Cargo.toml",
        "--target-dir", ROOT / "target", "--", "-Lnative=" + str(d), "-lstatic=sample")
    host = ROOT / "target/debug" / (binary + (".exe" if WIN else ""))
    run(host, project / "images/sample.Example.xs")


if __name__ == "__main__":
    main()
