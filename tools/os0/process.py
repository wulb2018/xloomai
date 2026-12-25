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


def main(compiler):
    version = subprocess.check_output([compiler, "-vV"], text=True)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    if fields["host"] != ("x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"):
        sys.exit("unexpected rustc host")
    if WIN:
        BASE.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=BASE) as build:
        exe = Path(build) / ("probe.exe" if WIN else "probe")
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", str(HERE.with_suffix(".rs")),
                        "-o", str(exe)], check=True)
        if not WIN and os.geteuid() == 0:
            Path(build).chmod(0o711)
            exe.chmod(0o755)
            cmd = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                   "--no-new-privs", sys.executable, "-I", "-B", str(HERE), "--observe", str(exe)]
            data = json.loads(subprocess.check_output(cmd, env={}))
        else:
            data = repeat(exe)
    print(json.dumps(dict(target=fields["host"], rustc=fields["release"],
                          commit=fields["commit-hash"], samples=data), indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--observe" and not WIN and os.geteuid() != 0:
        print(json.dumps(repeat(Path(sys.argv[2]))))
    elif len(sys.argv) == 2:
        main(sys.argv[1])
    else:
        sys.exit("process.py PATH_TO_LOCAL_RUSTC")
