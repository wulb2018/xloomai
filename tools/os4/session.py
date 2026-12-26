"""L17: compare bounded, real X sessions with the 147 native process observations."""
import base64
import json
import os
import subprocess
import sys
from host import ROOT, WIN, build, measure


def observe(d):
    exe = build(d, "session")
    system = "windows" if WIN else "linux"
    baseline = json.loads((ROOT / f"tools/os0/process-{system}.json").read_bytes())["samples"]
    command = [exe]
    reuse = "--reuse" in sys.argv
    if reuse:
        if sys.platform != "linux":
            raise RuntimeError("PID namespace required")
        parent = os.readlink("/proc/self/ns/pid")
        command = ["unshare", "--pid", "--fork", "--mount-proc", "--net",
                   exe, "--private-pids", parent]
    report = json.loads(subprocess.check_output(command, cwd=d, stdin=subprocess.DEVNULL, timeout=35))
    def check(ok, key):
        if not ok:
            raise ValueError(key)

    def chunk(mode, channel="out"):
        return base64.b64decode(report[mode]["ok"][channel]["chunk"]["data"], validate=True)

    for mode in ("early", "dual", "terminal", "tree"):
        r = report[mode]["ok"]
        check(r["pid"] > 0 and r["late"] == "broken_pipe", mode)
        done = r["done"]
        if mode != "tree":
            code = baseline["nonzero"]["code"] if mode == "early" else 0
            check(done["reason"] is None and done["status"] == {"exited": {"code": code}}, mode)
        check(done["out_cut"] == done["err_cut"] == (mode == "dual"), mode)
    check(baseline["early"]["writer_result"] == "BrokenPipe", "147")
    check(baseline["dual"]["content_equal"] and chunk("dual") == b"A"*64 and
          chunk("dual", "diagnostic") == b"B"*64, "dual drain")
    check(report["tree"]["ok"]["done"]["reason"] == "deadline" and
          chunk("tree").strip() == b"leaf", "tree")
    check(b"pty" in chunk("terminal"), "terminal")
    if not WIN:
        failure = report["strict"]["err"]
        check(failure["state"] == "not_started" and
              failure["cause"]["kind"] == {"other": {"name": "unsupported"}}, "strict_tree")
    if reuse:
        first, second = report["reused"]
        check(first == second and first > 20000, f"private PID reuse: {first}, {second}")
        print("private PID reuse", report["reused"], file=sys.stderr)
    return dict(system=system, drained_each=524288, retained_each=64, early=report["early"]["ok"]["done"]["status"],
                tree=report["tree"]["ok"]["done"], terminal="ConPTY" if WIN else "PTY")


if __name__ == "__main__":
    measure("session", observe)
