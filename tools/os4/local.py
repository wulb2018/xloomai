"""Exercise host-owned paired IPC endpoints and a bounded temporary file view."""
import json
import subprocess
from host import build, measure


def observe(d):
    exe = build(d, "local")
    return json.loads(subprocess.check_output([exe], cwd=d, stdin=subprocess.DEVNULL, timeout=25))


if __name__ == "__main__":
    measure("local", observe)
