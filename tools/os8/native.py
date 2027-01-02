"""Observe the trusted local native threads example and its dynamic C client."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
WIN = os.name == "nt"
X = ROOT / "target/debug" / ("x.exe" if WIN else "x")
EXAMPLE = ROOT / "spec/native-examples/threads.x"
TARGET = "x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"


def run(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, timeout=90).decode(errors="replace")


def observe(base):
    source = EXAMPLE.read_text(encoding="utf8")
    for name, old, new, reason in [
        ("locked", "const answer = join(worker)",
         "const mutex = mutex_new(0)\n    const guard_before = lock(mutex)\n"
         "    const answer = join(worker)\n    unlock(guard_before)", "a thread cannot be started or waited for while a lock is held"),
        ("order", "order: release_order", "order: acquire", "the type, lifetime or options of atomic_store are not valid"),
    ]:
        path = base / (name + ".x")
        path.write_text(source.replace(old, new), encoding="utf8")
        p = subprocess.run([X, "native", path, "--target", TARGET], capture_output=True, timeout=15)
        diagnostic = (p.stderr + p.stdout).decode(errors="replace")
        if not p.returncode or reason not in diagnostic:
            raise RuntimeError(name, diagnostic[:400])
        print(name, "rejected", flush=True)

    client = Path(__file__).with_suffix(".c").resolve()
    for mode in ("default", "scalar"):
        d = base / mode
        flags = ["--scalar"] if mode == "scalar" else []
        run(sys.executable, "compiler/codegen/native/build.py", EXAMPLE, "--x", X, "--out", d, *flags)
        size = run(d / ("program.exe" if WIN else "program")).strip()
        if size != ("16" if WIN else "24"):
            raise RuntimeError(size)
        if WIN:
            run("cl", "/nologo", "/I.", client, "/Fe:client.exe", cwd=d)
            deps = run("dumpbin", "/dependents", "xnative.dll", cwd=d)
            names = [s.strip() for s in deps.splitlines()
                     if len(s.split()) == 1 and s.strip().lower().endswith(".dll")]
        else:
            run("cc", "-I.", client, "-ldl", "-o", "client", cwd=d)
            deps = run("readelf", "-d", "libxnative.so", cwd=d)
            names = [s.split("[")[-1].split("]")[0] for s in deps.splitlines() if "(NEEDED)" in s]
        print(mode, size, run(d / ("client.exe" if WIN else "client"), cwd=d).strip(), names)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        observe(Path(tmp))
