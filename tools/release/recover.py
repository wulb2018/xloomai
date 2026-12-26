"""Reopen synthetic slot records in fresh X processes. No installer or service."""
import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

SOURCE = Path(__file__).resolve().with_suffix(".x")
ROOT = SOURCE.parents[2]
X = ROOT / "target/debug" / ("x.exe" if os.name == "nt" else "x")
PHASES = "offered confirmed staged saved migrated activated healthy committed restored".split()
NORMAL = "confirm stage backup convert switch_slot mark_healthy commit finished finished".split()


def scenario(n):
    i = n % len(PHASES)
    prior, candidate = "ab" if (n // len(PHASES)) % 2 == 0 else "ba"
    changed = 5 <= i <= 7
    tag = base64.b64encode(bytes(32)).decode()
    proposal = dict(operation=str(n), product="fixture", previous=prior, candidate=candidate,
                    from_version="old", to_version="new", digest=tag, permissions=tag, config=1)
    state = dict(proposal=proposal, revision=n + 1, phase=PHASES[i],
                 active=candidate if changed else prior, config=2 if changed else 1,
                 snapshot=1 if 3 <= i <= 7 else None, staged_config=2 if 4 <= i <= 7 else None)
    rollback = "finished" if i == 8 else ("restore" if changed else "discard")
    failure = "finished" if i >= 7 else rollback
    pending = {5: "probe", 6: "restore"}.get(i, NORMAL[i])
    unhealthy = "restore" if i in (5, 6) else NORMAL[i]
    expected = [NORMAL[i], rollback, failure, pending, unhealthy,
                "prompt" if i == 0 else failure, failure, "inspect", "inspect", "inspect"]
    return state, expected


def usage(child):
    if os.name != "nt":
        import resource
        data = resource.getrusage(resource.RUSAGE_CHILDREN)
        return data.ru_utime + data.ru_stime, data.ru_maxrss * 1024
    import ctypes as c
    kernel = c.WinDLL("kernel32", use_last_error=True)
    handle = c.c_void_p(int(child._handle))  # CPython retains it until Popen is released
    times = [c.c_uint64() for _ in range(4)]
    if not kernel.GetProcessTimes(handle, *(c.byref(t) for t in times)):
        raise c.WinError(c.get_last_error())
    # PROCESS_MEMORY_COUNTERS contains two DWORDs followed by eight SIZE_Ts.
    counters = (c.c_size_t * 8)()
    class Counters(c.Structure):
        _fields_ = [("cb", c.c_uint32), ("faults", c.c_uint32), ("sizes", type(counters))]
    mem = Counters()
    mem.cb = c.sizeof(mem)
    if not kernel.K32GetProcessMemoryInfo(handle, c.byref(mem), mem.cb):
        raise c.WinError(c.get_last_error())
    return (times[2].value + times[3].value) / 10000000, mem.sizes[0]


def run(d, count):
    protected = d / "user.data"
    protected.write_bytes(b"untouched")
    live = d / "active.json"
    pending = d / "staging.tmp"
    times = []
    cpu = peak = 0
    env = os.environ.copy()
    env["PATH"] = os.path.join(os.environ["SystemRoot"], "System32") if os.name == "nt" else "/usr/bin:/bin"
    start = time.perf_counter()
    for n in range(count):
        tick = time.perf_counter_ns()
        state, expected = scenario(n)
        snapshot = json.dumps({"state": state})
        pending.write_text(snapshot, encoding="ascii")
        pending.replace(live)
        pending.write_text(snapshot[:len(snapshot) // 2], encoding="ascii")
        with subprocess.Popen([X, "run", SOURCE, "decisions", "--json",
                               live.read_text(encoding="ascii")], cwd=d, env=env,
                              stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as child:
            try:
                out, _ = child.communicate(timeout=15)
            except subprocess.TimeoutExpired:
                child.kill()
                child.communicate()
                raise
            if child.returncode:
                raise RuntimeError(n, child.returncode)
            seconds, memory = usage(child)
            cpu = cpu + seconds if os.name == "nt" else seconds
            peak = max(peak, memory)
        if json.loads(out) != expected or live.read_text(encoding="ascii") != snapshot:
            raise RuntimeError(n, expected, out)
        times.append((time.perf_counter_ns() - tick) // 1000)
    if protected.read_bytes() != b"untouched":
        raise RuntimeError("fixture changed")
    times.sort()
    return dict(rounds=count, decisions=10 * count, elapsed=time.perf_counter() - start,
                child_cpu=cpu, peak_bytes=peak,
                us=[times[(count * p - 1) // 100] for p in (50, 95, 99, 100)])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as folder:
        print(json.dumps(run(Path(folder), 18 if args.smoke else 1000)))
