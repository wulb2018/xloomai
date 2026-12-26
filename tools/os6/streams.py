"""Verify in-memory PCM and capture decisions without physical devices."""
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "os4"))
from host import build, measure


def observe(d, unit):
    exe = build(d, unit, HERE / (unit + ".x"), host_dir=HERE)
    return json.loads(subprocess.check_output([exe], cwd=d, timeout=40,
                                              stdin=subprocess.DEVNULL))


if __name__ == "__main__":
    for unit in ("audio", "portal"):
        measure(unit, lambda d: observe(d, unit))
