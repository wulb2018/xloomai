"""Compare format 2 output with the original reference header, object and client."""
import argparse
import copy
import json
from pathlib import Path
import re
import subprocess
import tempfile

from layout import ABI, HOST, ROOT, TARGETS, WIN, run

FLAGS = (["cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/I", ABI] if WIN else
         ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-I", ABI])
SIGNATURE = "fn transform(input: AbiRecord) -> AbiRecord uses fire"


def compare_symbols(report, names):
    functions = [f["name"] for f in report["functions"]]
    if sorted(functions) != sorted(names):
        raise ValueError("object symbols")


def machine(data):
    if WIN:
        if data[:2] != b"\x64\x86":
            raise ValueError("COFF machine")
    elif data[:6] != b"\x7fELF\x02\x01" or data[18:20] != b"\x3e\x00":
        raise ValueError("ELF machine")


def probe(x, folder):
    def load(name):
        return json.loads((ROOT / "spec/abi-examples" / (name + ".json")).read_bytes())

    single = load("functions")
    doc = copy.deepcopy(single)
    doc["functions"].extend(load("visit")["functions"])
    transform, visit = doc["functions"]
    expected = [
        dict(transform, c_type="abi_record (*)(abi_record)", x_signature=SIGNATURE, success_code=None),
        dict(visit, x_name="abi_visit", success_code=0, x_signature=None,
             c_type="int (*)(const uint8_t *, size_t, uint32_t (*)(void *, uint8_t), void *, uint32_t *)"),
    ]

    def emit(system, mode, source=doc):
        (folder / "input.json").write_text(json.dumps(source), encoding="ascii")
        return run([x, "abi", "input.json", "--target", TARGETS[system], "--emit", mode], folder)

    obj = "reference.obj" if WIN else "reference.o"
    run([*FLAGS, "/c" if WIN else "-c", ABI / "reference.c"], folder)
    data = (folder / obj).read_bytes()
    machine(data)
    wrong = bytearray(data)
    index = 0 if WIN else 18
    wrong[index:index+2] = b"\x64\xaa" if WIN else b"\xb7\x00"
    try:
        machine(wrong)
    except ValueError as error:
        rejected = {"arch": str(error)}
    else:
        raise ValueError("accepted ARM64")
    symbols = run(["dumpbin", "/symbols", obj] if WIN else ["nm", "-g", "--defined-only", obj], folder)
    prefix = rb"External\s+\|\s+" if WIN else rb" T "
    names = re.findall(prefix + rb"(abi_\w+)\s*$", symbols, re.M)
    names = sorted(name.decode("ascii") for name in names)
    for system, target in TARGETS.items():
        report = json.loads(emit(system, "json"))
        compare_symbols(report, names)
        if report["version"] != 2 or report["target"] != target or report["functions"] != expected:
            raise ValueError(report)
        src = emit(system, "x", single)
        if SIGNATURE.encode() not in src:
            raise ValueError("X signature")
        (folder / "api.x").write_bytes(src)
        run([x, "check", "api.x"], folder)
        result = subprocess.run([x, "abi", "input.json", "--target", target, "--emit", "x"],
                                cwd=folder, capture_output=True, timeout=30)
        if result.returncode != 0 or result.stdout != src:
            raise ValueError("unstable X output")
        emit(system, "c-check")
        result = subprocess.run([x, "abi", "input.json", "--target", target, "--emit", "x"],
                                cwd=folder, capture_output=True, timeout=30)
        if result.returncode != 1 or result.stdout or b"abi_visit" not in result.stderr:
            raise ValueError("partial X output for callback")

    def compile_check(header, error=None):
        (folder / "check.c").write_bytes(b'#include "reference.h"\n' + header)
        run([*FLAGS, "/c" if WIN else "-c", "check.c"], folder, error)

    compile_check(emit(HOST, "c-check"))
    client = "client.exe" if WIN else "client"
    link = ["/Fe:client.exe", "check.obj", obj] if WIN else ["-o", client, "check.o", obj]
    run([*FLAGS, ABI / "main.c", *link], folder)
    actual = json.loads(run([folder / client], folder))
    if actual != json.loads((ABI / (HOST + ".json")).read_bytes()):
        raise ValueError(actual)
    for label in ("added", "removed"):
        changed = copy.deepcopy(doc)
        if label == "added":
            changed["functions"].append(dict(transform, name="abi_extra", x_name="extra"))
        else:
            changed["functions"].pop()
        try:
            compare_symbols(json.loads(emit(HOST, "json", changed)), names)
        except ValueError as error:
            if str(error) != "object symbols":
                raise
            rejected[label] = str(error)
        else:
            raise ValueError(label)
    for label in ("return", "out"):
        changed = copy.deepcopy(doc)
        if label == "return":
            changed["functions"][0]["returns"] = "abi_inner"
            rejected[label] = "abi_transform prototype"
        else:
            changed["functions"][1]["params"][-1]["type"] = "int32_t"
            rejected[label] = "abi_visit prototype"
        compile_check(emit(HOST, "c-check", changed), rejected[label])
    other = "linux" if WIN else "windows"
    rejected["target"] = "Expected " + TARGETS[other]
    compile_check(emit(other, "c-check"), rejected["target"])
    return dict(host=TARGETS[HOST], symbols=names, results=actual["results"], rejected=rejected)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("x", type=Path)
    with tempfile.TemporaryDirectory(prefix="functions-") as directory:
        print(json.dumps(probe(parser.parse_args().x.resolve(strict=True), Path(directory)), indent=2))
