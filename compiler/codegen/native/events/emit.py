"""Lower the checked counting primitive only. No framework calls or driver entry."""

import argparse
import json
from pathlib import Path
import subprocess


def emit():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--x", type=Path, required=True)
    p.add_argument(
        "--target",
        required=True,
        choices=("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"),
    )
    p.add_argument("--out", type=Path, required=True)
    opts = p.parse_args()
    source = Path(__file__).with_name("count.x").resolve()
    cmd = [opts.x.resolve(strict=True), "native", source, "--target", opts.target]
    checked = json.loads(subprocess.check_output(cmd))
    if (
        checked["format"] != "x-native-1"
        or checked["target"] != opts.target
        or checked["unwind"] != "forbidden"
        or checked["records"]
    ):
        p.error("unexpected numeric target")
    [fn] = checked["functions"]
    [op] = fn["ops"]
    if (
        fn["name"] != "accumulate"
        or not fn["export"]
        or fn["shared"] is not None
        or fn["params"] != ["current", "delta"]
        or op["op"] != "add"
        or op["args"] != fn["params"]
        or not op["result"]
        or op["cleanup"]
    ):
        p.error("only a single checked addition is supported")
    with opts.out.open("x", encoding="ascii") as out:
        out.write(
            "static inline long long x_accumulate(long long current, long long delta) {\n"
            "    return current + delta;\n}\n"
        )


if __name__ == "__main__":
    emit()
