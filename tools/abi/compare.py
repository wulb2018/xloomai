"""Compare two reference runs. Keep layout differences separate from behavior."""
import json
from pathlib import Path
import sys


def read(path, expected):
    value = json.loads(Path(path).read_bytes())
    if value["target"] != expected or set(value) != {"target", "width_bits", "layout_bytes", "results"}:
        sys.exit("unexpected target or schema")
    return value


def differences(a, b, prefix=""):
    if a.keys() != b.keys():
        sys.exit("different fields at " + prefix)
    for key in sorted(a):
        path = prefix + key
        if isinstance(a[key], dict):
            yield from differences(a[key], b[key], path + ".")
        elif a[key] != b[key]:
            yield path, {"windows": a[key], "linux": b[key]}


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("compare.py WINDOWS_JSON LINUX_JSON")
    win = read(sys.argv[1], "x86_64-pc-windows-msvc")
    linux = read(sys.argv[2], "x86_64-linux")
    report = {k: dict(differences(win[k], linux[k])) for k in ("width_bits", "layout_bytes")}
    report["results_equal"] = win["results"] == linux["results"]
    print(json.dumps(report, indent=2, sort_keys=True))
    if not report["results_equal"]:
        sys.exit("behavior mismatch")
