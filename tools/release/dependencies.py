"""Inspect only the three tools in a locally built L27 batch; never execute them."""
import ctypes as c
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tarfile
import tempfile
import zipfile

WIN = os.name == "nt"
HERE = Path(__file__).resolve().parent


def run(*args):
    return subprocess.check_output(args, timeout=15, stderr=subprocess.STDOUT).decode("ascii", "replace")


def inspect(path):
    if WIN:
        text = run("dumpbin", "/headers", "/dependents", str(path))
        if not re.search("8664 machine", text, re.I):
            raise ValueError("not AMD64")
        names = sorted(set(re.findall(r"(?im)^\s*([\w.-]+\.dll)\s*$", text)))
        if not names:
            raise ValueError("missing import table")
        system = Path(os.environ["SystemRoot"]) / "System32"
        missing = [name for name in names if not name.lower().startswith(("api-ms-", "ext-ms-"))
                   and not (system / name).is_file()]
        return dict(imports=names, absent_in_system32=missing)
    text = run("readelf", "-W", "-h", "-V", "-d", str(path))
    if "X86-64" not in text:
        raise ValueError("not x86_64")
    names = sorted(set(re.findall(r"Shared library: \[(.*?)\]", text)))
    versions = re.findall(r"Name: GLIBC_([0-9.]+)", "\n".join(
        line for line in text.splitlines() if "WEAK" not in line))
    cached = {line.split()[0] for line in run("/sbin/ldconfig", "-p").splitlines()
              if "x86-64" in line and "=>" in line}
    return dict(imports=names, glibc=max(versions, key=lambda v: tuple(map(int, v.split(".")))),
                absent_in_cache=sorted(set(names)-cached))


def main(batch):
    if not re.fullmatch("[A-Za-z0-9][A-Za-z0-9_-]{0,63}", batch):
        raise ValueError("batch name")
    folder = HERE / "out" / batch
    suffix = "windows-x64.zip" if WIN else "linux-x64.tar.gz"
    package, = folder.glob("x-*-" + suffix)
    checksum = sha256(package.read_bytes()).hexdigest()
    lines = (folder / "SHA256SUMS").read_text().splitlines()
    if not any(checksum + mark + package.name in lines for mark in ("  ", " *")):
        raise ValueError("batch digest")
    tools = {}
    with tempfile.TemporaryDirectory() as tmp, (zipfile.ZipFile(package) if WIN
            else tarfile.open(package)) as archive:
        names = archive.namelist() if WIN else archive.getnames()
        for name in ("x", "xhost", "xtest"):
            filename = name + (".exe" if WIN else "")
            member, = [item for item in names if item.endswith("/" + filename) and item.count("/") == 1]
            file = Path(tmp) / filename
            with (archive.open(member) if WIN else archive.extractfile(member)) as stream:
                data = stream.read(128 * 1024 * 1024 + 1)
                if len(data) > 128 * 1024 * 1024:
                    raise ValueError("binary too large")
                file.write_bytes(data)
            tools[name] = inspect(file)
        # Absolute nonexistent file, never search PATH or override host library paths.
        try:
            c.CDLL(str(Path(tmp) / ("absent.dll" if WIN else "absent.so")))
        except OSError as error:
            missing = dict(rejected=True, code=getattr(error, "winerror", error.errno))
        else:
            raise RuntimeError("absent dependency loaded")
    sdk = dict(msvc=os.environ["VCToolsVersion"], windows_kit=os.environ["WindowsSDKVersion"].strip("\\"),
               node=run("node", "--version").strip()) if WIN else dict(
        cc=run("cc", "-dumpfullversion").strip(), glibc=run("getconf", "GNU_LIBC_VERSION").strip(),
        openssl=run("pkg-config", "--modversion", "openssl").strip())
    print(json.dumps(dict(batch=batch, archive=package.name, sha256=checksum, system=platform.release(),
                          rustc=run("rustc", "-V").strip(), cargo=run("cargo", "-V").strip(),
                          sdk=sdk, tools=tools, missing_control=missing), indent=2, sort_keys=True))


if __name__ == "__main__":
    main(sys.argv[1])
