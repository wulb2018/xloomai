"""Bounded lifecycle and event accounting reference. Only synthetic work."""
import argparse
from collections import Counter
import ctypes as c
import json
import math
import os
from pathlib import Path
import platform
from queue import Queue, Full
import threading
from time import perf_counter_ns as clock, process_time_ns, sleep


def resources():
    if os.name != "nt":
        root = Path("/proc/self")
        rss = int((root / "statm").read_text().split()[1]) * os.sysconf("SC_PAGE_SIZE")
        return dict(fds=len(os.listdir(root / "fd")), threads=len(os.listdir(root / "task")),
                    regions=len((root / "maps").read_bytes().splitlines()), rss=rss)

    kernel = c.WinDLL("kernel32", use_last_error=True)
    proc = c.c_void_p(-1)
    handles = c.c_ulong()
    # PROCESS_MEMORY_COUNTERS on Win64: two DWORDs and eight SIZE_Ts.
    memory = (c.c_size_t * 9)()
    if not kernel.GetProcessHandleCount(proc, c.byref(handles)):
        raise c.WinError()
    if not kernel.K32GetProcessMemoryInfo(proc, memory, c.sizeof(memory)):
        raise c.WinError()
    create = kernel.CreateToolhelp32Snapshot
    create.restype = c.c_void_p
    snapshot = c.c_void_p(create(4, 0))
    if snapshot.value == proc.value:
        raise c.WinError()
    try:
        entry = (c.c_ulong * 7)(28)
        threads = 0
        more = kernel.Thread32First(snapshot, entry)
        while more:
            threads += entry[3] == os.getpid()
            entry[0] = 28
            more = kernel.Thread32Next(snapshot, entry)
        if c.get_last_error() != 18:
            raise c.WinError()
    finally:
        kernel.CloseHandle(snapshot)
    # Count committed regions, not pages. MEMORY_BASIC_INFORMATION64.
    info = (c.c_uint64 * 6)()
    address = regions = 0
    while kernel.VirtualQuery(c.c_void_p(address), info, c.sizeof(info)):
        regions += (info[4] & 0xffffffff) == 0x1000
        address = info[0] + info[3]
    if not regions or not threads:
        raise RuntimeError("incomplete process sample")
    return dict(handles=handles.value, threads=threads, regions=regions, rss=memory[2])


def percentiles(samples):
    ordered = sorted(samples)
    return {f"p{p}": ordered[math.ceil(len(ordered)*p/100)-1] for p in (50, 95, 99, 100)}


class Reference:
    """One slot with a new generation on each reopen, one outstanding wait."""
    def __init__(self):
        self.active = {}
        self.pending = set()

    def open(self, generation):
        if self.active or self.pending:
            raise RuntimeError("not drained")
        self.active[0] = generation
        self.pending.add(generation)

    def cancel(self, generation):
        if generation not in self.pending:
            return False
        self.pending.remove(generation)
        return True

    def deliver(self, generation, kind):
        if self.active.get(0) != generation:
            return "stale"
        if kind == "cancel":
            if not self.cancel(generation) or self.cancel(generation):
                raise RuntimeError("cancel not exactly once")
        if kind == "end":
            if self.pending or self.active.pop(0) != generation:
                raise RuntimeError("invalid close")
        return kind


def measure(rounds, delay_us, factory=Reference):
    source = factory()
    events = Queue(maxsize=4)
    gate = threading.Event()
    ack = Queue()
    counts = Counter()
    times = []
    startup = clock()

    def consume():
        ack.put(None)
        while True:
            gate.wait()
            item = events.get()
            if item is None:
                return
            generation, seq, kind, start = item
            if delay_us:
                sleep(delay_us / 1e6)
            try:
                outcome = source.deliver(generation, kind)
            except Exception as exc:
                ack.put(exc)
                return
            if kind == "end":
                gate.clear()
            ack.put((generation, seq, outcome, clock() - start))

    worker = threading.Thread(target=consume, daemon=True)
    worker.start()
    ack.get(timeout=5)
    startup = clock() - startup
    samples = []
    try:
        for g in range(-50, rounds):
            if g == 0:
                counts.clear()
                times.clear()
                baseline = resources()
                start_cpu, start = process_time_ns(), clock()
            source.open(g)
            sent = {}
            for seq in range(10):
                kind = ("data" if seq < 6 else ("cancel", "data", "error", "end")[seq-6])
                owner = g-1 if seq == 7 else g
                event = (owner, seq, kind, clock())
                if seq < 6:
                    try:
                        events.put_nowait(event)
                    except Full:
                        counts["overflow"] += 1
                        continue
                else:
                    gate.set()
                    events.put(event, timeout=5)
                sent[seq] = (owner, "stale" if owner != g else kind)
            for _ in range(len(sent)):
                result = ack.get(timeout=5)
                if isinstance(result, Exception):
                    raise result
                owner, seq, outcome, latency = result
                if sent.pop(seq, None) != (owner, outcome):
                    raise RuntimeError("duplicate or wrong owner")
                counts[outcome] += 1
                times.append(latency)
            if sent or not ack.empty() or not events.empty() or source.active or source.pending:
                raise RuntimeError("unsettled generation")
            if g >= 0 and (g + 1) % 250 == 0:
                samples.append(resources())
        elapsed = clock() - start
        cpu = process_time_ns() - start_cpu
        finish = resources()
    finally:
        gate.set()
        events.put(None, timeout=5)
        worker.join(timeout=5)
    if worker.is_alive() or sum(counts.values()) != 10*rounds:
        raise RuntimeError("worker or event leak")
    return dict(delay_us=delay_us, counts=counts, missing=0, duplicate=0,
                rounds=rounds, startup_ns=startup, latency_ns=percentiles(times),
                elapsed_ns=elapsed, cpu_ns=cpu, accepted_per_s=round(len(times)*1e9/elapsed),
                baseline=baseline, samples=samples, drained=finish, joined=resources())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", type=int, default=1000, choices=range(1, 10001), metavar="1..10000")
    args = parser.parse_args()
    print(json.dumps(dict(system=platform.system(), python=platform.python_version(),
                          runs=[measure(args.rounds, delay) for delay in (0, 100)]), indent=2))
