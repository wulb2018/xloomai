"""Build the std-only probe with a local rustc. Emit a versioned, repeatable snapshot."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def main(compiler):
    version = subprocess.check_output([compiler, "-vV"], text=True)
    facts = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    host = facts["host"]
    if host not in ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"):
        sys.exit("expected Windows or Linux x86_64")
    source = Path(__file__).resolve().with_suffix(".rs")
    target = source.parents[2] / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as folder:
        exe = Path(folder) / ("lexical.exe" if "windows" in host else "lexical")
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", str(source), "-o", str(exe)], check=True)
        raw = subprocess.check_output([str(exe)], timeout=15)
        if raw != subprocess.check_output([str(exe)], timeout=15):
            sys.exit("outputs differ")
    report = json.loads(raw)
    if not report["lossy_collision"] or not all(row["equal"] for row in report["raw"]):
        sys.exit("unexpected system string behavior")
    report.update(rustc=facts["release"], commit=facts["commit-hash"], target=host)
    print(json.dumps(report, ensure_ascii=True, indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("lexical.py PATH_TO_LOCAL_RUSTC")
    main(sys.argv[1])
