"""Build the X12 directory observer in a disposable, host-controlled directory."""
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from demo import HERE, ROOT, WIN, TARGET, X, run
from dynamic import link_host


def build_lib(d, spec, lib, scope):
    header = subprocess.check_output([X, "abi", spec / "watch.json", "--target", TARGET,
                                      "--emit", "c-header"])
    (d / "watch.h").write_bytes(header)
    if WIN:
        run("cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/MT", "/LD",
            "/I.", "/I" + str(spec), spec / "watch-windows.c", scope, "/link",
            "/export:x_watch", "/export:x_directory_scope_v1", "/out:" + str(lib), cwd=d)
    else:
        run("cc", "-std=c11", "-Wall", "-Werror", "-fPIC", "-shared", "-I.", "-I", spec,
            spec / "watch-linux.c", scope, "-o", lib, cwd=d)


def main():
    spec = ROOT / "spec/abi-examples/watch"
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="observer-") as tmp:
        d = Path(tmp)
        lib = d / ("observer.dll" if WIN else "observer.so")
        build_lib(d, spec, lib, HERE / "watch/scope.c")
        base = dict(version=1, publisher="demo", library="observer", target=TARGET,
                    adapter=1, isolation="trusted", artifact=hashlib.sha256(lib.read_bytes()).hexdigest())
        entry = dict(symbol="x_watch", permission="directory.observe", blocking=True, lifetime="call")
        request = dict(base, package="demo.observe", minimum="1.0.0", imports=[entry])
        offer = dict(base, release="1.0.0", api=json.loads((spec / "watch.json").read_bytes()),
                     exports=[dict(entry, c_type="int (*)(uint32_t, x_watch_batch *)")])
        for name, data in (("request", request), ("offer", offer)):
            (d / (name + ".json")).write_text(json.dumps(data), encoding="utf8")
        out = d / "binding"
        summary = json.loads(subprocess.check_output([
            sys.executable, "-B", HERE / "bind.py", spec / "watch.json",
            d / "request.json", d / "offer.json", lib, d / "watch.h",
            "--target", TARGET, "--x", X, "--module", "watch", "--directory-scope", "--out", out]))
        package = d / "package"
        package.mkdir()
        for file in ("x.pack", "watch.x"):
            shutil.copyfile(spec / file, package / file)
        shutil.copyfile(out / "watch.x", package / "api.x")
        run(X, "build", package, "--offline", "--out", d / "images")
        exe = link_host(d, d, HERE / "watch/main.rs")
        folder = d / "granted"
        folder.mkdir()
        run(exe, summary["binding"], d / "images/watch.Watch.xs", folder)


if __name__ == "__main__":
    main()
