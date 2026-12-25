"""174: supervise an offline C producer + Rust host, including a blocked child."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from dynamic import HERE, HOST, WIN, require, run

# One slot. Generation 0 in the current column means admission is closed.
COLUMNS = ["generation", "current", "stop_requested", "received", "rejected",
           "in_flight", "producer_stop_sent", "joined", "drained"]
# Event, generation, current admission, received, rejected, in flight.
ORDER = [
    ("registered",          1, 1, 0, 0, 0),
    ("normal",              1, 1, 1, 0, 0),
    ("entered",             1, 1, 2, 0, 1),
    ("stopped",             1, 0, 2, 0, 1),
    ("repeat_stop",         1, 0, 2, 0, 1),
    ("old_returned",        1, 0, 2, 0, 0),
    ("late_before_rebind",  1, 0, 2, 1, 0),
    ("registered",          2, 2, 0, 0, 0),
    ("late_after_rebind",   1, 2, 2, 2, 0),
    ("stale_stop",          1, 2, 2, 2, 0),
    ("new_delivery",        2, 2, 1, 0, 0),
    ("self_stop",           2, 0, 2, 0, 1),
    ("self_returned",       2, 0, 2, 0, 0),
    ("late_after_self_stop",2, 0, 2, 1, 0),
    ("producer_stop",       1, 0, 2, 2, 0),
    ("joined",              1, 0, 2, 2, 0),
    ("producer_stop",       2, 0, 2, 1, 0),
    ("joined",              2, 0, 2, 1, 0),
]
RUNS = 3
LIMIT = 10
BLOCK_LIMIT = 2


def build(folder, compiler):
    source = HERE / "producer.c"
    if WIN:
        run(folder, "cl.exe", "/nologo", "/std:c11", "/TC", "/W4", "/WX", "/O2",
            "/MT", "/c", source)
        run(folder, "link.exe", "/nologo", "/WX", "/DLL", "producer.obj", "/OUT:abi174.dll",
            "/EXPORT:abi_start", "/EXPORT:abi_post", "/EXPORT:abi_take", "/EXPORT:abi_join")
    else:
        run(folder, "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-O2",
            "-fPIC", "-pthread", "-shared", "-Wl,-z,defs", source, "-o", "libabi174.so")
    host = folder / ("lifetime.exe" if WIN else "lifetime")
    fields = dict(line.split(": ", 1) for line in run(folder, compiler, "-vV").decode().splitlines()
                  if ": " in line)
    require(fields["host"] == HOST, "native target")
    run(folder, compiler, "--edition=2021", "-O", "-Dwarnings", "-Cpanic=abort",
        HERE / "lifetime.rs", "-o", host, ABI174_BUILD=str(folder))
    command = [host]
    if not WIN and os.geteuid() == 0:
        folder.chmod(0o711)
        host.chmod(0o755)
        (folder / "libabi174.so").chmod(0o755)
        command = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                   "--no-new-privs", host]
    return command, fields["release"]


def observe(folder, command, blocked):
    env = os.environ.copy()
    env.pop("ABI174_STALL", None)
    if blocked:
        env["ABI174_STALL"] = "1"
    with subprocess.Popen(command, cwd=folder, env=env, stdout=subprocess.PIPE) as child:
        try:
            raw, _ = child.communicate(timeout=BLOCK_LIMIT if blocked else LIMIT)
        except subprocess.TimeoutExpired:
            child.kill()
            raw, _ = child.communicate(timeout=LIMIT)
            require(blocked and child.returncode != 0, "unexpected watchdog termination")
        else:
            require(not blocked and child.returncode == 0, "unexpected host exit")
    return raw.decode("ascii").splitlines()


def events(lines):
    rows = []
    for expected, line in zip(ORDER, lines, strict=True):
        event, *values = line.split()
        state = dict(zip(COLUMNS, map(json.loads, values), strict=True))
        observed = (event, state["generation"], state["current"], state["received"],
                    state["rejected"], state["in_flight"])
        require(observed == expected, "event " + expected[0])
        require(state["stop_requested"] == (state["current"] != state["generation"]), "stop")
        require(state["producer_stop_sent"] == (event in ("producer_stop", "joined")), "producer stop")
        require(state["joined"] == (event == "joined") == state["drained"], "drain")
        rows.append(dict(event=event, **state))
    return rows


def verify(lines):
    require(lines[-2:] == ["contexts_released", "library_released"], "release order")
    rows = events(lines[:-4])
    packets = {}
    for line, name, markers in zip(lines[-4:-2], ("packets1", "packets2"), ((1, 2), (5, 6)), strict=True):
        key, value = line.split(" ", 1)
        packets[key] = json.loads(value)
        require(key == name and packets[key] == [[m, 0, 255, 128] for m in markers], "owned bytes")
    return dict(events=rows, **packets, release_order=lines[-2:],
                callback_thread_distinct_from_owner=True)


def main(compiler):
    base = HERE.parents[1] / "target" if WIN else Path("/var/tmp")
    if WIN:
        base.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="abi174-", dir=base) as directory:
        folder = Path(directory).resolve()
        command, version = build(folder, compiler)
        full = [observe(folder, command, False) for _ in range(RUNS)]
        report = verify(full[0])
        require(all(lines == full[0] for lines in full), "repeat")
        partial = observe(folder, command, True)
        require(partial == full[0][:5], "blocked child must stop before drain and release")
    print(json.dumps(dict(target=HOST, rustc=version, normal_runs=RUNS, identical=True,
                          deadline_seconds=LIMIT, normal=report,
                          blocked=dict(deadline_seconds=BLOCK_LIMIT, last_event=report["events"][4],
                                       killed_and_reaped=True, release_observed=False)),
                     indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("lifetime.py PATH_TO_LOCAL_RUSTC")
    main(str(Path(sys.argv[1]).resolve(strict=True)))
