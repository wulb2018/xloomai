"""147: local rustc, a fresh working directory and a synthetic environment only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve()
WIN = sys.platform == "win32"
BASE = HERE.parents[2] / "target" if WIN else Path("/var/tmp")
SYNTHETIC = {"X147_KEEP": "keep", "X147_EMPTY": "parent",
             "X147_OVERRIDE": "parent", "X147_REMOVE": "parent"}


def observe(exe):
    with tempfile.TemporaryDirectory(dir=BASE) as work:
        # The Rust supervisor owns its children and enforces their deadlines.
        raw = subprocess.check_output([exe], cwd=work, env=SYNTHETIC, stdin=subprocess.DEVNULL)
    results = {}
    for line in raw.decode("utf8").splitlines():
        field, value = line.split("\t", 1)
        mode, key = field.split(".", 1)
        results.setdefault(mode, {})[key] = json.loads(value)
    return results


def repeat(exe):
    first = observe(exe)
    if first != observe(exe):
        sys.exit("inconsistent observations")
    return first


def main(compiler, extended=False):
    version = subprocess.check_output([compiler, "-vV"], text=True)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    if fields["host"] != ("x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"):
        sys.exit("unexpected rustc host")
    if WIN:
        BASE.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=BASE) as build:
        exe = Path(build) / ("probe.exe" if WIN else "probe")
        flags = ["--cfg", "l42"] if extended else []
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", *flags, str(HERE.with_suffix(".rs")),
                        "-o", str(exe)], check=True)
        if not WIN and os.geteuid() == 0:
            Path(build).chmod(0o711)
            exe.chmod(0o755)
            cmd = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                   "--no-new-privs", sys.executable, "-I", "-B", str(HERE), "--observe", str(exe)]
            data = json.loads(subprocess.check_output(cmd, env={}))
        else:
            data = repeat(exe)
    if extended:
        system = "windows" if WIN else "linux"
        original = json.loads(HERE.with_name(f"process-{system}.json").read_bytes())
        evidence = json.loads(HERE.with_name(f"errors-{system}.json").read_bytes())
        delta = {"opaque": data.pop("opaque")}
        for mode, key in (("early", "writer_result"), ("missing", "error")):
            operation = mode + "." + key
            item, = [row for row in evidence["errors"] if row["operation"] == operation]
            if item["portable_kind"] != data[mode][key] or item["raw_code"] is not None:
                sys.exit("unexpected 150 evidence: " + operation)
            delta[operation] = dict(portable_kind=item["portable_kind"],
                                    raw_domain="win32" if WIN else "errno",
                                    raw_code=data[mode].pop("raw"))
        if data != original["samples"]:
            sys.exit("147 baseline changed")
        data = delta
    print(json.dumps(dict(target=fields["host"], rustc=fields["release"],
                          commit=fields["commit-hash"], samples=data), indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--observe" and not WIN and os.geteuid() != 0:
        print(json.dumps(repeat(Path(sys.argv[2]))))
    elif len(sys.argv) == 3 and sys.argv[1] == "--extended":
        main(sys.argv[2], True)
    elif len(sys.argv) == 2:
        main(sys.argv[1])
    else:
        sys.exit("process.py [--extended] PATH_TO_LOCAL_RUSTC")
