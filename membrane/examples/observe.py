"""启动一次 PerfTuner，观察 Go 引擎里的变化。先设置 PYTHONPATH。"""
import subprocess
import sys

from xmembrane import Segment


def observe(engine):
    mode, = engine.get(4, "B")
    fps, bias = engine.get(8, "ff")
    return f"fps={fps:g} mode={mode} bias={bias:g}"


with Segment.open("x_portal_engine") as segment:
    seen, last = segment.read(4, 12), observe(segment)
    print(last, flush=True)
    with subprocess.Popen(sys.argv[1:]) as host:
        while host.poll() is None:
            # 有写入时马上醒来，超时只为了检查宿主是否已经退出。
            if not segment.wait(4, seen, timeout=0.1):
                continue
            seen, current = segment.read(4, 12), observe(segment)
            if current != last:
                print(current, flush=True)
                last = current
        print("after:", observe(segment))
        sys.exit(host.returncode)
