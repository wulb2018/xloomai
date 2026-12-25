"""Provision an X09 library, optionally with the trusted directory scope."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

import generate
import verify


def inspect_library(path, exports, directory=False):
    # Inspect without executing. Ordinary bindings still require zero imports.
    dependencies = []
    if directory:
        exports = [*exports, "x_directory_scope_v1"]
    if os.name == "nt":
        data = path.read_bytes()
        generate.checked(data[:2] == b"MZ", "expected PE")
        pe = int.from_bytes(data[60:64], "little")
        generate.checked(data[pe:pe + 6] == b"PE\0\0\x64\x86" and
                         data[pe+24:pe+26] == b"\x0b\x02", "expected PE32+ x64")
        dirs = pe + 24 + 112
        for index in ((11, 13) if directory else (1, 11, 13)):
            generate.checked(data[dirs+8*index:dirs+8*index+8] == bytes(8),
                             "imported dependencies are not allowed")
        if directory:
            listing = generate.command("dumpbin.exe", "/nologo", "/dependents", path)
            dependencies = sorted(line.strip().lower() for line in listing.splitlines()
                                  if re.fullmatch(r"\s+\S+\.dll\s*", line, re.I))
            generate.checked(dependencies == ["kernel32.dll"], "unexpected directory imports")
        listing = generate.command("dumpbin.exe", "/nologo", "/exports", path)
        found = set(re.findall(r"^\s*\d+\s+[0-9a-fA-F]+\s+[0-9a-fA-F]+\s+(\w+)\s*$",
                               listing, re.MULTILINE))
    else:
        with path.open("rb") as f:
            header = f.read(20)
        generate.checked(header.startswith(b"\x7fELF\x02\x01") and
                         header[16:] == b"\x03\x00\x3e\x00", "expected x86_64 shared object")
        dynamic = generate.command("readelf", "-dW", path)
        if directory:
            dependencies = sorted(re.findall(r"\(NEEDED\)[^\n]*\[([^\]]+)\]", dynamic))
            generate.checked(dependencies == ["ld-linux-x86-64.so.2", "libc.so.6"],
                             "unexpected directory imports")
            dynamic = dynamic.replace("(NEEDED)", "")
        generate.checked(not re.search(r"\((NEEDED|FILTER|AUXILIARY|AUDIT|DEPAUDIT|RPATH|RUNPATH)\)",
                                       dynamic), "imported dependencies are not allowed")
        listing = generate.command("nm", "-D", "--defined-only", path)
        found = set(re.findall(r"^[0-9a-fA-F]+ T (\w+)$", listing, re.MULTILINE))
        if not directory:
            generate.checked(not generate.command("nm", "-D", "-u", path).strip(),
                             "undefined external symbols")
    generate.checked(set(exports) <= found, "missing or forwarded export")
    return dependencies


def provision(args, tmp):
    # Use the same frozen bytes for negotiation, C checks and generated adapters.
    frozen = []
    for name in ("spec", "request", "offer"):
        file = tmp / (name + ".json")
        file.write_bytes(getattr(args, name).read_bytes())
        frozen.append(file)
    args.spec = frozen[0]
    plan = json.loads(generate.command(args.x, "abi", frozen[0], "--target", args.target,
                                      "--bind", *frozen[1:]))
    generate.checked(plan["authorized"] is False, "expected an unapproved binding plan")
    generate.checked(args.library.stat().st_size <= 64 << 20, "library exceeds 64 MiB")
    data = args.library.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    generate.checked(digest == plan["artifact"], "library digest mismatch")
    filename = digest + (".dll" if os.name == "nt" else ".so")
    lib = tmp / filename
    lib.write_bytes(data)
    names = [i["symbol"] for i in plan["imports"]]
    if args.directory_scope:
        generate.checked(plan["permissions"] == ["directory.observe"] and
                         plan["isolation"] == "trusted", "expected trusted directory grant")
    dependencies = inspect_library(lib, names, args.directory_scope)
    report = verify.verify(argparse.Namespace(spec=args.spec, x=args.x, module=args.module,
        header=args.header, target=args.target, library=None, lifetime="call"), tmp)
    generate.checked(report["stage"] == "compile", "header not verified")
    out = tmp / "binding"
    _, abi = generate.generate(argparse.Namespace(spec=args.spec, x=args.x, module=args.module,
        header=args.header.name, target=args.target, out=out), dynamic=True)
    generate.checked(abi == plan["abi"], "negotiated layout changed")
    lock = {"plan": plan, "module": args.module, "dependencies": dependencies,
            "wrapper": hashlib.sha256((out / "adapter.c").read_bytes()).hexdigest()}
    encoded = json.dumps(lock, sort_keys=True, separators=(",", ":")).encode()
    binding = hashlib.sha256(encoded).hexdigest()
    (out / "binding.json").write_bytes(encoded)
    (out / filename).write_bytes(data)
    code = (out / "adapter.rs").read_text(encoding="utf-8")
    fields = {"BINDING_DIGEST": binding, "ARTIFACT_DIGEST": digest,
              "BINDING_MODE": plan["isolation"].title(),
              "BINDING_PERMISSIONS": json.dumps(plan["permissions"]),
              "BINDING_SYMBOLS": json.dumps(names)}
    # Substitute in the generated prologue only, never in XIR or in a substituted string.
    prefix, marker, xir = code.partition('r##"')
    code = re.sub("|".join(fields), lambda m: fields[m.group()], prefix) + marker + xir
    (out / "adapter.rs").write_bytes(code.encode())
    args.out.mkdir(parents=True, exist_ok=False)
    for file in out.iterdir():
        (args.out / file.name).write_bytes(file.read_bytes())
    print(json.dumps({"binding": binding, "artifact": digest,
                      "isolation": plan["isolation"], "permissions": plan["permissions"]}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("spec", "request", "offer", "library", "header"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--x", required=True, type=Path)
    parser.add_argument("--target", choices=[generate.LINUX, generate.WINDOWS], required=True)
    parser.add_argument("--module", required=True)
    parser.add_argument("--directory-scope", action="store_true")
    parser.add_argument("--out", required=True, type=Path)
    try:
        with tempfile.TemporaryDirectory() as work:
            provision(parser.parse_args(), Path(work))
    except (ValueError, OSError, verify.Rejected, subprocess.TimeoutExpired) as e:
        parser.error(str(e))
