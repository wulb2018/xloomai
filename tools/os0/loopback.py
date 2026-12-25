"""156: compile locally, repeat the bounded probe and preserve both observations."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from errors import HERE, WIN, error
from methods import LINUX, WIN as WINDOWS

DEADLINE = 15


def decode(output):
    rows = {}
    for line in output.splitlines():
        if line.startswith("["):
            section = line[1:-1]
            if section in rows:
                raise ValueError("duplicate section")
            rows[section] = row = {}
            continue
        key, value, *extra = line.split("\t")
        if key in row:
            raise ValueError("duplicate observation")
        if not extra:
            row[key] = json.loads(value)
            continue
        code = json.loads(extra[0])
        record = error("156", section + "." + key, value, code,
                       "present" if code is not None else "absent",
                       True if code is not None else None)
        if WIN and code is not None:
            record["raw_domain"] = "winsock"
        row["bind_error" if key == "stopped" and "bound" not in row else key] = record
    return rows


def check(rows):
    mapped = "::ffff:127.0.0.1"
    if not (rows[mapped]["mapped"] and rows[mapped]["ipv6"] and
            rows[mapped]["canonical"] == "127.0.0.1" and not rows[mapped]["loopback"]):
        raise ValueError("unexpected mapped address")
    for ip in ("127.0.0.1", "::1"):
        if not rows[ip]["loopback"] or rows[ip]["canonical"] != ip:
            raise ValueError("unexpected loopback")
        for protocol in ("tcp", "udp"):
            key = protocol + "/" + ip
            row = rows[key]
            if ip == "::1" and "connected" not in row and ("bind_error" in row or "stopped" in row):
                continue  # Keep the actual setup error. No evidence for later operations.
            if not row.get("complete"):
                raise ValueError((key, row))
            if row["nonblocking"]["portable_kind"] != "WouldBlock" or (
                    row["timeout"]["portable_kind"] not in ("WouldBlock", "TimedOut")):
                raise ValueError((key, row))
            if protocol == "tcp":
                valid = (0 < row["first_count"] < row["capacity"] and
                         row["empty_request"] == row["server_eof"] == row["client_eof"] == 0 and
                         row["received"] == [65, 0, 255, 128, 90] and row["reverse"] == [0, 254])
            else:
                small = row["undersized"]
                valid = (row["first"] == [1, 0, 255] and row["second"] == [2] and
                         row["empty_datagram"] == [] and row["after_empty"] == [3] and
                         row["after_large"] == [10] and
                         (small == row["sent_large"][:row["capacity"]] or
                          isinstance(small, dict) and small["portable_kind"] not in ("TimedOut", "WouldBlock")))
            if not valid:
                raise ValueError((key, row))


def main(compiler):
    version = subprocess.check_output([compiler, "-vV"], text=True, timeout=10)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    if fields["host"] != (WINDOWS if WIN else LINUX):
        sys.exit("expected native x86_64 MSVC or Linux GNU compiler")
    base = HERE.parents[2] / "target" if WIN else Path("/var/tmp")
    if WIN:
        base.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as folder:
        exe = Path(folder) / ("loopback.exe" if WIN else "loopback")
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", str(HERE / "loopback.rs"),
                        "-o", str(exe)], check=True, timeout=90)
        command = [str(exe)]
        if not WIN and os.geteuid() == 0:
            Path(folder).chmod(0o711)
            exe.chmod(0o755)
            command = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                       "--no-new-privs", *command]
        runs = [decode(subprocess.check_output(command, text=True, timeout=DEADLINE)) for _ in range(2)]
    for rows in runs:
        check(rows)
    report = dict(target=fields["host"], rustc=fields["release"], commit=fields["commit-hash"],
                  deadline_seconds=DEADLINE, observations_equal=runs[0] == runs[1], runs=runs)
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("loopback.py PATH_TO_LOCAL_RUSTC")
    main(sys.argv[1])
