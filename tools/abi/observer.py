"""L12. Build the local provider and feed loss signals through the generated adapter."""
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
NATIVE = ROOT / "runtime/core/native"
sys.path.insert(0, str(NATIVE))
from watch import TARGET, WIN, X, build_lib, link_host

# Only the two small nonzero waits below are reserved by this fixture.
WRAPPER = """
int x_watch(uint32_t ms, x_watch_batch *out) {
    if (ms != 17 && ms != 18) return real_watch(ms, out);
    x_watch_batch b = {0};
#ifdef _WIN32
    b.platform = 1;
#else
    b.platform = 2;
#endif
    if (ms == 17) b.status = 2;
    else b.used = 1;
    *out = b;
    return 0;
}
"""


def probe(d):
    spec = ROOT / "spec/abi-examples/watch"
    source = "watch-windows.c" if WIN else "watch-linux.c"
    for name in ("scope.h", "watch.json"):
        shutil.copyfile(spec / name, d / name)
    unit = (spec / source).read_text(encoding="utf8")
    if unit.count("int x_watch(") != 1:
        raise ValueError(source)
    (d / source).write_text(unit.replace("int x_watch(", "static int real_watch(") + WRAPPER, encoding="utf8")
    lib = d / ("local.dll" if WIN else "local.so")
    build_lib(d, d, lib, NATIVE / "watch/scope.c")
    info = subprocess.check_output(["dumpbin", "/dependents", lib] if WIN else ["readelf", "-d", lib])
    pattern = rb"^\s*([\w.-]+\.dll)\s*$" if WIN else rb"\(NEEDED\).*?\[(.*?)\]"
    imports = sorted(s.decode("ascii") for s in re.findall(pattern, info, re.I | re.M))
    if not imports:
        raise ValueError("missing imports")
    base = dict(version=1, publisher="demo", library="observer", target=TARGET,
                adapter=1, isolation="trusted", artifact=hashlib.sha256(lib.read_bytes()).hexdigest())
    entry = dict(symbol="x_watch", permission="directory.observe", blocking=True, lifetime="call")
    request = dict(base, package="demo.observe", minimum="1.0.0", imports=[entry])
    offer = dict(base, release="1.0.0", api=json.loads((d / "watch.json").read_bytes()),
                 exports=[dict(entry, c_type="int (*)(uint32_t, x_watch_batch *)")])
    for name, data in (("request", request), ("offer", offer)):
        (d / (name + ".json")).write_text(json.dumps(data), encoding="utf8")
    out = d / "binding"
    summary = json.loads(subprocess.check_output([
        sys.executable, "-B", NATIVE / "bind.py", d / "watch.json",
        d / "request.json", d / "offer.json", lib, d / "watch.h",
        "--target", TARGET, "--x", X, "--module", "watch", "--directory-scope", "--out", out]))
    package = d / "package"
    package.mkdir()
    for name in ("x.pack", "watch.x"):
        shutil.copyfile(spec / name, package / name)
    shutil.copyfile(out / "watch.x", package / "api.x")
    subprocess.run([X, "build", package, "--offline", "--out", d / "images"], check=True)
    host = (NATIVE / "watch/main.rs").read_text(encoding="utf8")
    anchor = '    let first = dir.join("alpha");'
    if host.count(anchor) != 1:
        raise ValueError("review R12 host")
    extra = '    for ms in [17, 18] { println!("loss {ms} {}", once(&tools, ms)?); }\n'
    (d / "probe.rs").write_text(host.replace(anchor, extra + anchor), encoding="utf8")
    exe = link_host(d, d, d / "probe.rs")
    folder = d / "granted"
    folder.mkdir()
    result = subprocess.check_output([exe, summary["binding"], d / "images/watch.Watch.xs", folder],
                                     timeout=25, encoding="utf8")
    print(json.dumps(dict(imports=imports, target=TARGET, lines=result.splitlines()), ensure_ascii=True))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="observer-") as temp:
        probe(Path(temp))
