"""Run x, xhost and xtest from a trusted offline Windows or Linux distribution."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fingerprints(tools):
    result = {}
    for name, path in tools.items():
        require(path.is_file() and not path.is_symlink(), f"{name}: expected a regular file")
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(block)
        result[name] = digest.hexdigest()
    return result


def check(directory, report):
    windows = sys.platform == "win32"
    require(windows or sys.platform == "linux", "unsupported platform")
    target = "x86_64-pc-windows-msvc" if windows else "x86_64-unknown-linux-gnu"
    suffix = ".exe" if windows else ""
    tools = {name: directory / (name + suffix) for name in ("x", "xhost", "xtest")}
    report.update(system=platform.system(), release=platform.release(),
                  machine=platform.machine(), libc=platform.libc_ver())
    report["sha256"] = fingerprints(tools)
    with tempfile.TemporaryDirectory(prefix="x offline ") as name:
        work = Path(name)
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("X_")}
        env.update(TEMP=name, TMP=name, TMPDIR=name, PATH=str(directory))

        def run(stage, tool, *args, expected=0):
            report["stage"] = stage
            process = subprocess.run([tools[tool], *args], cwd=work, env=env, timeout=60,
                                     stdin=subprocess.DEVNULL, capture_output=True)
            require(process.returncode == expected, f"{stage}: exit {process.returncode}")
            return process.stdout.decode("utf-8").splitlines()

        doctor, = run("doctor", "x", "doctor", "--json")
        header = json.loads(doctor)
        require(header == dict(version=1, executed=False, target=target,
                               xhost="header_match", xtest="header_match"), "unexpected header")
        report["doctor"] = header
        (work / "sample.x").write_text(
            "/// Probe.\nstrand Check @1 {\n    /// Echo.\n"
            "    tool echo(n: I64) -> I64 {\n        return n\n    }\n}\n", encoding="ascii")
        run("build", "x", "build", "sample.x", "--offline", "--out", "images")
        reply = run("echo", "xhost", "images/sample.Check.xs", "--call-json", '1.echo={"n":7}')
        require("1.echo = 7" in reply, "unexpected host reply")
        report["echo"] = 7
        (work / "sample_test.x").write_text(
            'test "positive" {\n    expect 40 + 2 == 42\n}\n'
            'test "negative" {\n    expect 40 + 2 == 43\n}\n', encoding="ascii")
        rows = run("test", "x", "test", "sample_test.x", "--json", expected=1)
        positive, negative, totals = map(json.loads, rows)
        require(positive["test"] == "positive" and positive["status"] == "pass",
                "positive control failed")
        require(negative["test"] == "negative" and negative["status"] == "fail"
                and negative["reason"] == "expect" and negative["expect"]["line"] == 5,
                "missing intentional assertion failure")
        require(totals["summary"] == {"total": 2, "pass": 1, "fail": 1, "skip": 0, "snapshots": 0},
                "unexpected test counts")
        report["controls"] = {"positive": "pass", "negative": "expect", "skip": 0}
        report["stage"] = "recheck"
        require(fingerprints(tools) == report["sha256"], "program files changed")
    report.update(stage="done", ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="trusted directory with all three executables")
    args = parser.parse_args()
    report = dict(version=1, ok=False, stage="files")
    try:
        check(args.directory.resolve(), report)
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as error:
        report["error"] = type(error).__name__
        if type(error) is ValueError:
            report["detail"] = str(error)
    print(json.dumps(report, sort_keys=True))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
