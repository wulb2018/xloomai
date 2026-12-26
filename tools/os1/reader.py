"""Build the public X reader and a temporary observation host. Offline only."""
import argparse
import hashlib
import json
import zipfile
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from time import perf_counter_ns, sleep
from stress import percentiles

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
WIN = os.name == "nt"
CACHE = ROOT / "target" if WIN else Path.home() / ".cache" / ("abi180-" + ROOT.name)
EXE = ".exe" if WIN else ""


def observe(export=None):
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        directory = Path(tmp)
        shutil.copyfile(HERE / "reader.x", directory / "reader.x")
        shutil.copyfile(ROOT / "spec/examples/process_status.x", directory / "process_status.x")
        shutil.copyfile(ROOT / "Cargo.lock", directory / "Cargo.lock")
        def build(cwd, target, *args):
            subprocess.run(["cargo", "build", "--offline", "-j2", "--target-dir", target, *args],
                           cwd=cwd, timeout=900, check=True)
        target = ROOT / "target" if export else CACHE / "compiler"
        build(ROOT, target, "--locked", "-p", "x")
        x = target / "debug" / ("x" + EXE)
        for unit in ("reader.x", "process_status.x"):
            subprocess.run([x, "build", unit, "--out", "."], cwd=directory,
                           timeout=30, check=True, stdout=subprocess.DEVNULL)
        def quote(path):
            return json.dumps(path.as_posix(), ensure_ascii=False)
        (directory / "Cargo.toml").write_text(f"""
[workspace]
resolver = "2"
[package]
name = "reader_probe"
version = "0.0.0"
edition = "2021"
[[bin]]
name = "reader_probe"
path = {quote(HERE / 'reader.rs')}
[profile.dev]
panic = "abort"
[dependencies]
x_runtime = {{ path = {quote(ROOT / "runtime/core")} }}
x_agent = {{ path = {quote(ROOT / "runtime/agent")} }}
x_files = {{ path = {quote(ROOT / "runtime/files")} }}
serde_json = "1"
""", encoding="utf8")
        adapter = target if export else CACHE / "adapter"
        build(directory, adapter)
        helper = adapter / "debug" / ("reader_probe" + EXE)
        version = subprocess.check_output(["rustc", "-V"], text=True).strip()
        if not export:
            return measure(helper, directory, version)
        with zipfile.ZipFile(export, "x", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.write(__file__, "__main__.py")
            archive.write(HERE / "stress.py", "stress.py")
            archive.write(helper, helper.name)
            archive.writestr("version", version)
            for name in images():
                archive.write(directory / name, name)
        return dict(sha256=hashlib.sha256(export.read_bytes()).hexdigest(), version=version)


def images():
    for unit in ("reader.Meter", "reader.Mail", "process_status.Version"):
        for suffix in (".xs", ".tools.json"):
            yield unit + suffix


def standalone():
    with tempfile.TemporaryDirectory(dir=HERE.parent) as tmp, zipfile.ZipFile(HERE) as archive:
        directory = Path(tmp)
        helper = directory / ("reader_probe" + EXE)
        for name in (helper.name, *images()):
            (directory / name).write_bytes(archive.read(name))
        helper.chmod(0o700)
        return measure(helper, directory, archive.read("version").decode())


def measure(helper, directory, version):
    def run(*args):
        return json.loads(subprocess.check_output([helper, *args], cwd=directory, timeout=25))
    cases = run()
    def mixed():
        report = run("measure")
        rounds = report.pop("round_ns")
        total = sum(report[k] for k in ("messages", "cancelled", "expired", "drained"))
        if len(rounds) != 1000 or total != 10000 or report["reweaves"] != 10:
            raise RuntimeError(report)
        report["round_ns"] = percentiles(rounds)
        report["terminals_per_second"] = round(total * 1000000000 / sum(rounds))
        return report
    usage = mixed()
    restart = mixed()
    (directory / "bench").mkdir()
    (directory / "bench/input").write_bytes(b"abcd")
    samples = run("bench")
    cold, jitter = [], []
    for i in range(110):
        start = perf_counter_ns()
        sleep(.001)
        jitter.append(perf_counter_ns()-start-1000000)
        start = perf_counter_ns()
        result = run("single")
        cold.append(perf_counter_ns()-start)
        if result != 22:
            raise RuntimeError("cross-process result")
    samples.update(new_process=cold[10:], sleep_overshoot=jitter[10:])
    return dict(cases=cases, usage=usage, restart=restart, profile="dev", warmup=10, repeats=100,
                version=version,
                ns={key:percentiles(values) for key,values in samples.items()})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--export", type=Path, help="make a trusted same-platform Python archive")
    args = parser.parse_args()
    if HERE.is_file():
        if args.export:
            parser.error("export requires a source tree")
        report = standalone()
    else:
        CACHE.mkdir(exist_ok=True, parents=True)
        report = observe(args.export)
    print(json.dumps(report, indent=2, sort_keys=True))
