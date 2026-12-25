"""180: build only local sources, run the C main, then replay via direct Tools calls."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
WIN = sys.platform == "win32"
HOST = "x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"
EXE = ".exe" if WIN else ""
# Do not put Linux artifacts in a Windows cargo target directory on a mounted drive.
CACHE = (Path.home() / ".cache" / ("abi180-" + ROOT.name)
         if not WIN and ROOT.as_posix().startswith("/mnt/") else ROOT / "target" / "abi180")
ENV = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_BUILD_JOBS="2")


def invoke(directory, *args, data=None, timeout=60, **settings):
    result = subprocess.run(args, cwd=directory, env=dict(ENV, **settings), input=data,
                            stdout=subprocess.PIPE, timeout=timeout)
    if result.returncode:
        sys.stderr.buffer.write(result.stdout)
        sys.exit(f"{Path(args[0]).name} failed ({result.returncode})")
    return result.stdout


def check(ok, message):
    if not ok:
        raise ValueError(message)


def build(directory):
    # Both fixtures are named state.x, so even the incompatible image has the
    # same strand identity and version. The only contract difference is delta.
    x_dir = CACHE / "compiler"
    invoke(ROOT, "cargo", "build", "--offline", "--locked", "-p", "x",
           "--target-dir", x_dir, timeout=900)
    x = x_dir / "debug" / ("x" + EXE)
    images = {}
    for case, source in (("good", "state.x"), ("bad", "wrong.x")):
        folder = directory / case
        folder.mkdir()
        shutil.copyfile(HERE / source, folder / "state.x")
        invoke(folder, x, "build", "state.x", "--out", ".")
        image = folder / "state.Ledger.xs"
        check(image.is_file(), "image")
        images[case] = image

    # A new workspace and disposable lockfile. Reuse pinned versions without
    # changing the source workspace, even on a fresh offline build.
    def quote(path):
        return json.dumps(path.as_posix(), ensure_ascii=False)

    (directory / "Cargo.toml").write_text(f"""
[workspace]
resolver = "2"
[package]
name = "abi180"
version = "0.0.0"
edition = "2021"
[lib]
crate-type = ["cdylib"]
path = {quote(HERE / "bridge.rs")}
[[bin]]
name = "oracle"
path = {quote(HERE / "oracle.rs")}
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {{ path = {quote(ROOT / "runtime/core")} }}
x_agent = {{ path = {quote(ROOT / "runtime/agent")} }}
serde_json = "1"
""", encoding="utf8")
    shutil.copyfile(ROOT / "Cargo.lock", directory / "Cargo.lock")
    adapter = CACHE / "adapter"
    invoke(directory, "cargo", "build", "--offline", "--target-dir", adapter,
           "--lib", "--bin", "oracle", timeout=900,
           X180_GOOD=str(images["good"]), X180_BAD=str(images["bad"]))
    artifacts = adapter / "debug"
    rust = invoke(directory, "rustc", "-vV").decode()
    fields = dict(line.split(": ", 1) for line in rust.splitlines() if ": " in line)
    check(fields["host"] == HOST, "host")
    oracle = directory / ("oracle" + EXE)
    shutil.copyfile(artifacts / oracle.name, oracle)
    client = directory / ("client" + EXE)
    if WIN:
        shutil.copyfile(artifacts / "abi180.dll", directory / "abi180.dll")
        invoke(directory, "cl.exe", "/nologo", "/TC", "/std:c11", "/W4", "/WX", "/O2",
               "/c", HERE / "client.c")
        invoke(directory, "link.exe", "/nologo", "/WX", "client.obj",
               artifacts / "abi180.dll.lib", "/OUT:client.exe")
    else:
        shutil.copyfile(artifacts / "libabi180.so", directory / "libabi180.so")
        invoke(directory, "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-O2",
               HERE / "client.c", directory / "libabi180.so", "-o", "client")
        oracle.chmod(0o755)
    return client, oracle, fields["release"], images


def exercise(directory, client, oracle, prefix, scratch):
    temp = dict(TMP=str(scratch), TEMP=str(scratch), TMPDIR=str(scratch))
    raw = invoke(directory, *prefix, client, timeout=20, **temp)
    actions, statuses, counts = [], {}, {}
    for line in raw.decode("ascii").splitlines():
        kind, label, *parts = line.split()
        if kind == "value":
            tool, arg, result = parts
            actions.append(dict(slot=label, tool=tool, argument=int(arg), result=int(result)))
        elif kind == "status":
            check(label not in statuses, "duplicate status")
            statuses[label] = int(parts[0])
        elif kind == "counts":
            counts[label] = dict(zip(("live", "woven", "rejected", "calls", "cleaned"),
                                     map(int, parts), strict=True))
        else:
            raise ValueError("unknown record")
    check(len(actions) == counts["end"]["calls"] == 12, "calls")
    replay = "".join(f"{a['slot']} {a['tool']} {a['argument']}\n" for a in actions).encode()
    answer = invoke(directory, *prefix, oracle, data=replay, timeout=20, **temp)
    check([int(n) for n in answer.splitlines()] == [a["result"] for a in actions], "direct Tools")
    check(not any(scratch.iterdir()), "unreleased runtime files")
    return dict(actions=actions, statuses=statuses, counts=counts,
                direct_tools_equal=True, failed_outputs_unchanged=True, scratch_empty=True)


def main():
    if len(sys.argv) != 1:
        sys.exit("run.py takes no external inputs")
    CACHE.mkdir(parents=True, exist_ok=True)
    base = CACHE if WIN else Path("/var/tmp")
    with tempfile.TemporaryDirectory(dir=base, prefix="ledger-") as name:
        directory = Path(name).resolve()
        client, oracle, version, images = build(directory)
        scratch = directory / "scratch"
        scratch.mkdir(mode=0o700)
        prefix = []
        if not WIN and os.geteuid() == 0:
            directory.chmod(0o711)
            os.chown(scratch, 65534, 65534)
            for image in images.values():
                image.parent.chmod(0o711)
                image.chmod(0o644)
                image.with_suffix(".tools.json").chmod(0o644)
            (directory / "libabi180.so").chmod(0o755)
            prefix = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups", "--no-new-privs"]
        def digest():
            return [hashlib.sha256(p.read_bytes()).digest() for p in images.values()]
        before = digest()
        results = [exercise(directory, client, oracle, prefix, scratch) for _ in range(2)]
        check(before == digest() and before[0] != before[1], "image identity")
        check(results[0] == results[1], "repeat")
    print(json.dumps(dict(target=HOST, rustc=version, runs=2, equal=True, **results[0]),
                     indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
