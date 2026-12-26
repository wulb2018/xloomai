"""Check offline decisions only. The subprocess handles synthetic metadata."""
import json
import os
from pathlib import Path
import subprocess

SOURCE = Path(__file__).resolve().with_suffix(".x")
X = SOURCE.parents[2] / "target/debug" / ("x.exe" if os.name == "nt" else "x")


def check(method, args, expected):
    out = subprocess.check_output([X, "run", SOURCE, method, "--json", json.dumps(args)],
                                  timeout=20, stdin=subprocess.DEVNULL)
    if json.loads(out) != expected:
        raise RuntimeError(method)


if __name__ == "__main__":
    binding = dict(subject="dQ==", authority="test", instance="aQ==", caller="cA==",
                   target="local", purpose="demo", grant=1)
    check("migration", {"live": binding}, "verify")
    changes = dict(subject="dg==", authority="alternate", instance="ag==", caller="cQ==",
                   target="other", purpose="different", grant=2)
    for key, value in changes.items():
        check("migration", {"live": {**binding, key: value}}, "inspect")
    check("audio", {}, True)
    check("preview", {}, True)
    print("migration=8 audio=ok preview=ok")
