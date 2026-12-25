"""Combine recorded 141/147 evidence with bounded in-memory Rust observations."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
WIN = sys.platform == "win32"
DOMAIN = "win32" if WIN else "errno"


def source(path):
    data = (HERE / path).read_bytes().replace(b"\r\n", b"\n")
    return json.loads(data), hashlib.sha256(data).hexdigest()


def error(origin, operation, kind, code, state, system):
    return dict(source=origin, operation=operation, portable_kind=kind,
                raw_state=state, raw_domain=DOMAIN if code is not None else None,
                raw_code=code, system_returned=system)


def historical(files, proc):
    failures = []
    for group in ("file", "directory", "permissions"):
        rows = files[group]
        for key, code in rows.items():
            if key.endswith("_os_code"):
                name = key.removesuffix("_os_code")
                failures.append(error("141", group + "." + name, rows[name], code, "present", True))
    samples = proc["samples"]
    for mode, key in (("early", "writer_result"), ("missing", "error")):
        # 147 recorded ErrorKind only. Never fill the gap from a different operation.
        kind = samples[mode][key]
        if kind != "ok":
            failures.append(error("147", mode + "." + key, kind, None, "not_recorded", None))
    states = {}
    for mode, row in samples.items():
        if "code" not in row:
            continue
        states[mode] = dict(source="147", operation=mode, success=row["success"],
                            exit_code=row["code"], signal=row.get("signal"),
                            stop_requested=row.get("stop_requested", False),
                            stop_reason="probe_deadline" if mode == "hold" and row.get("stop_requested") else None,
                            deadline_ms=row.get("timeout_ms"), poll_wait_repeat_equal=row["poll_wait_repeat_equal"])
    states["missing"] = dict(source="147", operation="missing", started=False, exit_code=None,
                             signal=None, stop_reason=None)
    file = files["file"]
    reads = [
        dict(source="141", operation="file.empty_read", requested=0, count=file["empty_read"],
             outcome="zero_length_request"),
        dict(source="141", operation="file.past_read", requested=1, count=file["past_read"],
             outcome="eof" if file["past_read"] == 0 else "data"),
    ]
    for mode in ("empty", "binary"):
        reads.append(dict(source="147", operation=mode + ".eof", outcome="eof" if samples[mode]["eof"] else "unknown",
                          payload=samples[mode]["received"]))
    return failures, states, reads


def memory(compiler, observed_codes):
    base = HERE.parents[2] / "target" if WIN else Path("/var/tmp")
    if WIN:
        base.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as folder:
        exe = Path(folder) / ("errors.exe" if WIN else "errors")
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", str(HERE / "errors.rs"),
                        "-o", str(exe)], check=True)
        cmd = [str(exe), *map(str, sorted(observed_codes))]
        data = subprocess.check_output(cmd, timeout=5)
        if data != subprocess.check_output(cmd, timeout=5):
            sys.exit("inconsistent observations")
    failures, reads = [], []
    for line in data.decode().splitlines():
        operation, kind, detail, raw = line.split("\t")
        if operation in ("short_read", "eof"):
            reads.append(dict(source="150", operation="cursor.read", outcome=operation,
                              requested=int(kind), count=int(detail), payload=json.loads(raw)))
        else:
            code = json.loads(raw)
            row = error("150", operation, kind, code, "absent" if code is None else "present", False)
            row["rust_kind_debug"] = detail
            failures.append(row)
    if {r["raw_code"] for r in failures if r["operation"] == "reconstructed"} != observed_codes:
        sys.exit("raw code did not survive reconstruction")
    return failures, reads


def main(compiler):
    version = subprocess.check_output([compiler, "-vV"], text=True)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    suffix = "windows" if WIN else "linux"
    host = "x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"
    if fields["host"] != host:
        sys.exit("unexpected compiler host")
    history, sources = [], {}
    for stem in ("files", "process"):
        name = f"{stem}-{suffix}.json"
        snapshot, digest = source(name)
        if snapshot["target"] != host:
            sys.exit("wrong historical target")
        history.append(snapshot)
        sources[name] = dict(sha256_lf=digest, rustc=snapshot["rustc"], commit=snapshot["commit"])
    failures, states, reads = historical(*history)
    codes = {e["raw_code"] for e in failures if e["raw_state"] == "present"}
    errors, extra_reads = memory(compiler, codes)
    report = dict(target=host, rustc=fields["release"], commit=fields["commit-hash"],
                  sources=sources, errors=failures + errors, reads=reads + extra_reads,
                  process=states)
    print(json.dumps(report, sort_keys=True, indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("errors.py PATH_TO_LOCAL_RUSTC")
    main(sys.argv[1])
