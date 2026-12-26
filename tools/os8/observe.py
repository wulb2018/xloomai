"""Build the OS8 observation host and run in a private temporary directory."""
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "os4"))
from host import build, measure


def observe(d):
    exe = build(d, "observe", HERE / "observe.x", host_dir=HERE)
    return json.loads(subprocess.check_output([exe], cwd=d, timeout=45,
                                              stdin=subprocess.DEVNULL))


if __name__ == "__main__":
    measure("observe", observe)
