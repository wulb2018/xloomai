"""Collect an offscreen Trails report and replay it locally and over explicit loopback."""
import http.client
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
EXT = ".exe" if os.name == "nt" else ""
X = ROOT / "target/debug" / ("x" + EXT)
HOST = X.with_name("xhost" + EXT)
PRESENT = ROOT / "target/gpu32/debug" / ("present" + EXT)
ADDR = "127.0.0.1:8703"
BALLS = [dict(x=x, y=y, dx=dx, dy=dy) for x, y, dx, dy in
         [(480, 526, 3, 4), (704, 84, -2, 3), (132, 264, 4, -5)]]


def observe(d):
    src = shutil.copytree(ROOT / "spec/engine", d / "engine")
    out = d / "out"

    def build(name):
        subprocess.run([X, "build", src / name, "--offline", "--locked", "--out", out],
                       check=True, timeout=60, stdout=subprocess.DEVNULL)
        return out / (name + "." + name.title() + ".xs")

    def simulate(name, **args):
        reply = subprocess.check_output([X, "run", src / name, "simulate", "--offline",
                                         "--json", json.dumps(args, separators=(",", ":"))], timeout=60)
        return json.loads(reply)["ok"]

    provider, app = build("recorder"), build("trails")
    cmd = [PRESENT, app, "trails.Trails", "gpu", "run", "--provider", provider, "--offscreen"]
    if "--allow-software" in sys.argv:
        cmd.append("--allow-software")
    start = time.monotonic()
    data = subprocess.check_output(cmd, input=b'{"steps":60,"device":null}', timeout=130)
    print("elapsed", time.monotonic() - start, flush=True)
    report = json.loads(data)["ok"]
    inputs = report["inputs"]
    if len(inputs) != 60 or simulate("replay", balls=BALLS, inputs=inputs) != report["world"]:
        raise RuntimeError("independent replay mismatch")
    intervals = sorted(item["elapsed_us"] for item in inputs[1:])
    print("input intervals us median/p95/max", statistics.median(intervals),
          intervals[56], intervals[-1], "rate", 1e6 * len(intervals) / sum(intervals))
    session = dict(world=simulate("replay", balls=BALLS, inputs=[]), inputs=inputs)
    expected = simulate("simulation", session=session)
    if expected != report["world"]:
        raise RuntimeError("simulation mismatch")
    launch = [HOST, "--control", "--listen", ADDR + "=127.0.0.1:0", build("simulation"), "--serve"]
    denied = subprocess.run(launch, input=b"", capture_output=True, timeout=15)
    if not denied.returncode or b"--listen" not in denied.stdout or b"listening" in denied.stdout:
        raise RuntimeError("unexpected permission result", denied.stdout)
    with (src / "simulation/x.pack").open("a", encoding="ascii") as file:
        file.write('\nlisten "' + ADDR + '" to Simulation.web\n')
    build("simulation")
    with subprocess.Popen(launch, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        timer = threading.Timer(40, proc.kill)
        timer.start()
        try:
            for line in proc.stdout:
                event = json.loads(line)
                if event.get("event") == "listening":
                    break
            else:
                raise RuntimeError("no listener")
            host, port = event["address"].split(":")
            if host != "127.0.0.1":
                raise RuntimeError("unexpected endpoint")
            for sequence, status in [(inputs, 200), (inputs[:1] * 2, 422), (inputs, 200)]:
                conn = http.client.HTTPConnection(host, int(port), timeout=8)
                try:
                    conn.request("POST", "/simulate", json.dumps(dict(session, inputs=sequence)))
                    reply = conn.getresponse()
                    body = reply.read()
                    if reply.status != status or (status == 200 and json.loads(body) != expected):
                        raise RuntimeError(reply.status, body[:100])
                finally:
                    conn.close()
            print("frames", len(inputs), "replay and offline match, undeclared refused, HTTP 200 422 200")
        finally:
            try:
                proc.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
            finally:
                timer.cancel()
        if proc.returncode:
            raise RuntimeError(proc.returncode)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        observe(Path(tmp))
