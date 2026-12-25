"""Compile a generated static adapter against a trusted header and optionally link it."""
import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile

import generate


class Rejected(Exception):
    def __init__(self, stage, message):
        super().__init__(message)
        self.stage = stage


def run(directory, stage, *args):
    try:
        p = subprocess.run(args, cwd=directory, capture_output=True, timeout=60)
    except FileNotFoundError as e:
        raise Rejected("tool_missing", str(e)) from e
    except (OSError, subprocess.TimeoutExpired) as e:
        raise Rejected(stage, str(e)) from e
    if p.returncode:
        raw = p.stdout + p.stderr
        try:
            output = raw.decode("utf-8")
        except UnicodeDecodeError:
            output = raw.decode("mbcs" if os.name == "nt" else "utf-8", "replace")
        raise Rejected(stage, output.strip()[-4096:] or f"exit {p.returncode}")


def verify(args, directory):
    win = os.name == "nt"
    host = (platform.system(), platform.machine().lower())
    if (host[1] not in ("amd64", "x86_64") or
            host[0] != ("Windows" if args.target == generate.WINDOWS else "Linux")):
        raise Rejected("target", "use the matching native x86_64 compiler host")
    if args.lifetime != "call":
        raise Rejected("lifetime", "only synchronous call-scoped borrowing is supported")
    header = args.header.resolve()
    if not header.is_file():
        raise Rejected("header_missing", str(header))
    out = directory / "generated"
    if not args.x.is_file():
        raise Rejected("tool_missing", str(args.x))
    try:
        symbol, report = generate.generate(argparse.Namespace(
            spec=args.spec, x=args.x.resolve(), target=args.target, header=header.name,
            out=out, module=args.module))
    except (ValueError, OSError, subprocess.TimeoutExpired) as e:
        raise Rejected("declaration", str(e)) from e

    # The fresh generated directory contains no headers. Compile separately to
    # distinguish a header mismatch from an unresolved external.
    source = out / "adapter.c"
    if win:
        run(directory, "compile", "cl.exe", "/nologo", "/std:c11", "/TC", "/MD",
            "/W4", "/WX", "/c", "/I" + str(header.parent), source)
    else:
        run(directory, "compile", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror",
            "-pedantic", "-I", header.parent, "-c", source, "-o", "adapter.o")

    if args.library:
        lib = args.library.resolve()
        if not lib.is_file():
            raise Rejected("library_missing", str(lib))
        if lib.suffix.lower() not in ((".obj", ".lib") if win else (".o", ".a")):
            raise Rejected("library_format", "expected a native object or static archive")
        with lib.open("rb") as f:
            prefix = f.read(20)
        if lib.suffix.lower() in (".lib", ".a"):
            valid = prefix.startswith(b"!<arch>\n")
        elif win:
            valid = prefix.startswith(b"\x64\x86")
        else:
            valid = (prefix.startswith(b"\x7fELF\x02\x01") and
                     prefix[16:20] == b"\x01\x00\x3e\x00")
        if not valid:
            raise Rejected("library_format", "expected x86_64 object or regular archive")
        # Keep the adapter reachable even if the linker removes unused sections.
        # Never run the probe, and never instantiate or release a library handle.
        (directory / "probe.c").write_text(
            "#include <stdint.h>\n#include <stddef.h>\n"
            f"extern size_t {symbol}(size_t, const uint8_t *, size_t, uint8_t *, size_t);\n"
            "int main(void) { uint8_t byte = 0; "
            f"return {symbol}(SIZE_MAX, &byte, 0, &byte, 1) != SIZE_MAX; }}\n",
            encoding="ascii")
        if win:
            run(directory, "link", "cl.exe", "/nologo", "/std:c11", "/MD",
                "probe.c", "adapter.obj", lib, "/Fe:probe.exe")
        else:
            run(directory, "link", "cc", "-std=c11", "probe.c", "adapter.o", lib, "-o", "probe")

    return dict(ok=True, stage="link" if args.library else "compile", target=args.target,
                executed=False, entry=symbol, lifetime="call", release="none",
                functions=[dict(name=f["name"], signature=f["c_type"],
                                parameters=[p["mode"] for p in f["params"]],
                                success_code=f.get("success_code")) for f in report["functions"]])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spec", type=Path)
    parser.add_argument("--x", required=True, type=Path)
    parser.add_argument("--target", required=True, choices=[generate.WINDOWS, generate.LINUX])
    parser.add_argument("--module", required=True)
    parser.add_argument("--header", type=Path, required=True)
    parser.add_argument("--lifetime", required=True, help="call (no transfer or retention)")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--header-only", action="store_true")
    mode.add_argument("--library", type=Path)
    args = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory() as tmp:
            result = verify(args, Path(tmp))
    except Rejected as e:
        result = dict(ok=False, stage=e.stage, error=str(e))
    except OSError as e:
        result = dict(ok=False, stage="io", error=str(e))
    print(json.dumps(result, sort_keys=True))
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
