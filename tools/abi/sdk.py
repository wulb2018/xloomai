"""Capture a local C SDK manifest and exercise only a freshly built trusted fixture."""
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile

from layout import HOST, TARGETS, WIN, run

SOURCE = r"""
#include <stdint.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#ifdef _WIN32
#define API __declspec(dllexport)
#define TOOL _MSC_FULL_VER
#define CRT 0
#else
#define API __attribute__((visibility("default")))
#define TOOL (__GNUC__ * 10000 + __GNUC_MINOR__ * 100 + __GNUC_PATCHLEVEL__)
#define CRT (__GLIBC__ * 100 + __GLIBC_MINOR__)
#endif
_Static_assert(CHAR_BIT == 8 && sizeof(void *) == 8, "64 bit only");
_Static_assert(_Generic(&abs, int (*)(int): 1, default: 0), "abs prototype");
API int sdk_version(void) { return SDK_VERSION; }
API int sdk_call(int value) { return abs(value); }
#ifndef LIBRARY
int main(void) {
    printf("%d %d %d %d %zu %zu %zu\n", TOOL, CRT, CHAR_BIT, INT_MAX,
           sizeof(long), sizeof(size_t), sizeof(void *));
    return 0;
}
#endif
"""
WORKER = r"""
import ctypes, json, os, sys, time
from pathlib import Path

case, name = sys.argv[1:]
if case == 'exit':
    sys.exit(23)
if case == 'stall':
    print('ready', flush=True)
    time.sleep(30)
    sys.exit(24)
path = Path(name).resolve()
if path.parent != Path.cwd() or path.name != name:
    sys.exit(25)
print('loading', flush=True)
try:
    lib = ctypes.CDLL(str(path))
except OSError as e:
    if case != 'missing' or path.exists():
        raise
    print(json.dumps(['missing', getattr(e, 'winerror', None), str(e).replace(str(path), name)]))
    sys.exit(0)
lib.sdk_version.argtypes = []
lib.sdk_version.restype = ctypes.c_int
version = lib.sdk_version()
if version != 2:
    print(json.dumps(['version', version]))
    sys.exit(0)
if case == 'symbol':
    try:
        lib.sdk_absent
    except AttributeError:
        print(json.dumps(['symbol']))
        sys.exit(0)
print('calling', flush=True)
lib.sdk_call.argtypes = [ctypes.c_int]
lib.sdk_call.restype = ctypes.c_int
print(json.dumps(['ok', lib.sdk_call(-37)]))
"""


def digest(data):
    return hashlib.sha256(data).hexdigest()


def worker(folder, case, name):
    command = [sys.executable, "-I", "-B", "-c", WORKER, case, name]
    if case == "isolation":
        # Exercise launch failure before any library load. No fallback to plain Python.
        command.insert(0, str(folder / "absent-sandbox-provider.exe"))
    try:
        result = subprocess.run(command, cwd=folder, capture_output=True, timeout=3 if case == "stall" else 10)
    except FileNotFoundError as error:
        if case == "isolation" and error.errno == 2:
            return ["isolation_unavailable", error.errno]
        raise
    except subprocess.TimeoutExpired as error:
        if case == "stall" and (error.stdout or b"").strip() == b"ready":
            return ["timeout_reaped"]
        raise
    if case == "exit" and result.returncode == 23 and not result.stdout:
        return ["exit", 23]
    result.check_returncode()
    lines = result.stdout.splitlines()
    trace = [b"loading"]
    if case == "ok":
        trace.append(b"calling")
    if lines[:-1] != trace:
        raise ValueError((case, lines))
    return json.loads(lines[-1])


def probe(folder):
    (folder / "sdk.c").write_text(SOURCE, encoding="ascii", newline="\n")
    flags = (["cl.exe", "/nologo", "/std:c11", "/W4", "/WX", "/MD"] if WIN else
             ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-fno-builtin"])
    exe = "meta.exe" if WIN else "meta"
    args = (["/sourceDependencies", "deps.json", "/Fe:meta.exe"] if WIN else
            ["-MD", "-MF", "deps.d", "-o", exe])
    command = [*flags, "-DSDK_VERSION=2", "sdk.c", *args]
    run(command, folder)
    if WIN:
        headers = json.loads((folder / "deps.json").read_bytes())["Data"]["Includes"]
        roots = [Path(p) for p in os.environ["INCLUDE"].split(";") if p]
    else:
        headers = shlex.split((folder / "deps.d").read_text().replace("\\\n", " "))[2:]
        roots = [Path("/usr/include"), Path("/usr/lib/gcc")]
    inputs = {}
    for header in map(Path, headers):
        root = next(r for r in roots if header.is_relative_to(r))
        key = str(roots.index(root)) + "/" + header.relative_to(root).as_posix()
        inputs[key] = digest(header.read_bytes())
    if not any(key.endswith("/stdlib.h") for key in inputs):
        raise ValueError("missing stdlib.h")
    keys = ["compiler", "glibc", "CHAR_BIT", "INT_MAX", "long", "size_t", "pointer"]
    meta = dict(zip(keys, map(int, run([folder / exe], folder).split()), strict=True))
    if WIN:
        meta["WindowsSDK"] = os.environ["WindowsSDKVersion"].strip("\\")
        del meta["glibc"]
    if meta["long"] != (4 if WIN else 8) or meta["size_t"] != 8 or meta["INT_MAX"] != 2147483647:
        raise ValueError(meta)
    builds = []
    for version in (1, 2):
        name = f"fixture{version}" + (".dll" if WIN else ".so")
        options = ["/LD", "/Fe:" + name] if WIN else ["-shared", "-fPIC", "-o", name]
        builds.append([*flags, "-DLIBRARY", "-DSDK_VERSION=" + str(version), "sdk.c", *options])
        run(builds[-1], folder)
        if version == 1:
            old = name
    info = run(["dumpbin", "/dependents", name] if WIN else ["readelf", "-d", name], folder)
    pattern = rb"^\s*([\w.-]+\.dll)\s*$" if WIN else rb"\(NEEDED\).*?\[(.*?)\]"
    imports = sorted(s.decode("ascii") for s in re.findall(pattern, info, re.I | re.M))
    if not imports:
        raise ValueError("no runtime dependencies")
    cases = {}
    for case, expected in [("isolation", ["isolation_unavailable"]), ("missing", ["missing"]),
                           ("version", ["version", 1]), ("symbol", ["symbol"]),
                           ("exit", ["exit", 23]), ("stall", ["timeout_reaped"]), ("ok", ["ok", 37])]:
        library = {"version": old, "missing": "missing-" + name}.get(case, name)
        result = worker(folder, case, library)
        if result[:len(expected)] != expected:
            raise ValueError((case, result))
        cases[case] = result
    return dict(target=TARGETS[HOST], source=digest(SOURCE.encode()), generator=digest(Path(__file__).read_bytes()),
                commands=[command, *builds], metadata=meta, roots=[str(p) for p in roots],
                headers=inputs, imports=imports, cases=cases)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="sdk-") as temp:
        print(json.dumps(probe(Path(temp)), indent=2))
