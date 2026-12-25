"""Cross-generate OS2 v1 layouts. Compile only the local target against original C."""
import argparse
import copy
import json
import os
from pathlib import Path
import subprocess
import tempfile

ABI = Path(__file__).resolve().parent
ROOT = ABI.parents[1]
WIN = os.name == "nt"
TARGETS = {"windows": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}
HOST = "windows" if WIN else "linux"
SOURCE = """#include "reference.h"
#include "embedded/ledger.h"
typedef struct {
    uint16_t codes[3];
    abi_inner items[2];
    ledger_counts totals[1];
} sample_block;
#include "check.h"
"""


def run(args, folder, expected=None):
    result = subprocess.run(args, cwd=folder, capture_output=True, timeout=30)
    log = result.stdout + result.stderr
    if expected is None:
        if result.returncode == 0:
            return result.stdout
    elif result.returncode > 0 and expected.encode() in log:
        return
    raise RuntimeError((args, result.returncode, expected, log[:2400]))


def declarations():
    doc = json.loads((ROOT / "spec/abi-examples/reference.json").read_bytes())
    doc["records"].extend([
        {"name": "ledger_counts", "x_name": "LedgerCounts", "fields": [
            {"name": k, "type": "uint64_t"} for k in ("live", "woven", "rejected", "calls", "cleaned")
        ]},
        {"name": "sample_block", "x_name": "SampleBlock", "fields": [
            {"name": "codes", "type": "uint16_t", "count": 3},
            {"name": "items", "type": "abi_inner", "count": 2},
            {"name": "totals", "type": "ledger_counts", "count": 1},
        ]},
    ])
    return doc


def verify(report, system):
    baseline = json.loads((ABI / (system + ".json")).read_bytes())
    old_target = "x86_64-linux" if system == "linux" else TARGETS[system]
    if baseline["target"] != old_target or report["target"] != TARGETS[system] or report["version"] != 1:
        raise ValueError("wrong target or schema")
    expected = baseline["layout_bytes"]
    expected["ledger_counts"] = dict(size=40, align=8, live=0, woven=8, rejected=16, calls=24, cleaned=32)
    end = 8 + 2 * expected["abi_inner"]["size"]
    expected["sample_block"] = dict(size=end + 40, align=8, codes=0, items=8, totals=end)
    actual = {}
    for row, source in zip(report["records"], declarations()["records"], strict=True):
        name = source["name"]
        if row["name"] != name:
            raise ValueError(name)
        values = actual[name] = dict(size=row["size"], align=row["align"])
        for field, spec in zip(row["fields"], source["fields"], strict=True):
            if any(field[k] != spec.get(k) for k in ("name", "type", "count")):
                raise ValueError(field)
            values[field["name"]] = field["offset"]
            if field["count"]:
                stride = 2 if field["name"] == "codes" else expected[field["type"]]["size"]
                if field["size"] != stride * field["count"]:
                    raise ValueError(field)
    if actual != expected:
        raise ValueError((actual, expected))
    return actual


def probe(x, folder):
    (folder / "unit.c").write_text(SOURCE, encoding="ascii")
    doc = declarations()

    def emit(system, mode, data=doc):
        (folder / "input.json").write_text(json.dumps(data), encoding="ascii")
        return run([x, "abi", "input.json", "--target", TARGETS[system], "--emit", mode], folder)

    def compile_header(header, failure=None, packed=False):
        (folder / "check.h").write_bytes(header)
        if WIN:
            flags = ["cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/TC", "/c", "/I", ABI]
            if packed:
                flags.append("/Zp1")
        else:
            flags = ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-c", "-I", ABI]
            if packed:
                flags.append("-fpack-struct=1")
        run([*flags, "unit.c"], folder, failure)

    layouts = {}
    for system in TARGETS:
        layouts[system] = verify(json.loads(emit(system, "json")), system)
        (folder / "generated.x").write_bytes(emit(system, "x"))
        run([x, "check", "generated.x"], folder)
    header = emit(HOST, "c-check")
    compile_header(header)
    rejected = {}
    for label, index, key, value, diagnostic in [
        ("sign", 1, "type", "uint32_t", "abi_record.id type"),
        ("width", 2, "type", "uint32_t", "ledger_counts.live size"),
        ("length", 3, "count", 2, "sample_block.codes size"),
        ("element", 3, "type", "int16_t", "sample_block.codes type"),
    ]:
        invalid = copy.deepcopy(doc)
        invalid["records"][index]["fields"][0][key] = value
        compile_header(emit(HOST, "c-check", invalid), diagnostic)
        rejected[label] = diagnostic
    rejected["pack"] = "ledger_counts alignment"
    compile_header(header, rejected["pack"], packed=True)
    other = "linux" if WIN else "windows"
    rejected["target"] = "Expected " + TARGETS[other]
    compile_header(emit(other, "c-check"), rejected["target"])
    return {"compiled": TARGETS[HOST], "layouts": layouts, "rejected": rejected}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("x", type=Path, help="local x executable")
    with tempfile.TemporaryDirectory(prefix="layout-") as directory:
        print(json.dumps(probe(parser.parse_args().x.resolve(strict=True), Path(directory)), indent=2))
