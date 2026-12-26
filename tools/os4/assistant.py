"""Run only self-hosted child jobs inside temporary private workspaces."""
import json
import os
import shutil
import subprocess
from host import build, measure, ROOT, WIN, EXT


def observe(d):
    x = ROOT / "target/debug" / ("x" + EXT)
    examples = ROOT / "spec/examples"
    for now, through, expected in [(3600000, 0, [1, 2, 3, 4]), (100, 4, [])]:
        args = dict(origin_ms=0, now_ms=now, through=through)
        out = subprocess.check_output([x, "run", examples / "planner.x", "catch_up",
                                       "--json", json.dumps(args)], timeout=20)
        assert json.loads(out) == dict(slots=expected, through=4)
    env = {k: v for k, v in os.environ.items()
           if k not in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS")}
    shutil.copyfile(ROOT / "tools/bench/src/process.rs", d / "usage.rs")
    src = d / "staged"
    shutil.copytree(examples / "workspace_helper", src, ignore=shutil.ignore_patterns("x.lock"))
    code = src / "assistant.x"
    original = code.read_text(encoding="utf8")
    if not WIN:
        assert original.count("os.Containment.strict_tree") == 1
        original = original.replace("os.Containment.strict_tree", "os.Containment.group")
    code.write_text(original, encoding="utf8")
    exe = build(d, "assistant", src)
    image = "workspace_helper.Assistant.xs"

    def run(mode, folder=d):
        out = subprocess.check_output([exe, mode], cwd=folder, env=env,
                                      stdin=subprocess.DEVNULL, timeout=240)
        return json.loads(out)

    for folder in (d, d / "foreground"):
        work = folder / "work"
        work.mkdir(parents=True)
        (work / "fixture").write_bytes(b"private")
    code.write_text(original.replace("jobs.Lifetime.supervised", "jobs.Lifetime.foreground"),
                    encoding="utf8")
    subprocess.run([x, "build", src, "--offline", "--out", "foreground"],
                   cwd=d, check=True, stdout=subprocess.DEVNULL, timeout=30)
    run("foreground", d / "foreground")
    first = run("create")
    for _ in range(8):
        recovered = run("recover")
        assert recovered == first
    assert (d / "work/counter").read_bytes() == b"x"
    lost = run("lost")
    replayed = run("finish")
    assert lost == replayed
    code.write_text(original.replace("strand Assistant @1", "strand Assistant @2"),
                    encoding="utf8")
    subprocess.run([x, "build", src, "--offline", "--out", "next"],
                   cwd=d, check=True, stdout=subprocess.DEVNULL, timeout=30)
    assert (d / image).read_bytes() != (d / "next" / image).read_bytes()
    return run("measure")


if __name__ == "__main__":
    measure("assistant", observe)
