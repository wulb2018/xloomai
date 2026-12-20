"""启动一次 PerfTuner，观察 Go 引擎里的变化。先设置 PYTHONPATH。"""
import subprocess
import sys
import time

from xmembrane import Segment


def observe(engine):
    mode, = engine.get(4, "B")
    fps, bias = engine.get(8, "ff")
    return f"fps={fps:g} mode={mode} bias={bias:g}"


with Segment.open("x_portal_engine") as segment:
    last = observe(segment)
    print(last, flush=True)
    with subprocess.Popen(sys.argv[1:]) as host:
        while host.poll() is None:
            current = observe(segment)
            if current != last:
                print(current, flush=True)
                last = current
            time.sleep(0.005)
        print("after:", observe(segment))
        sys.exit(host.returncode)
