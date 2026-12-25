"""Report local X build prerequisites and smoke-test a trusted x/xhost pair."""
import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import struct
import subprocess
import sys
import tempfile

WINDOWS = sys.platform == "win32"
EXE = ".exe" if WINDOWS else ""
TARGETS = {"win32": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}


def execute(*args, cwd=None):
    try:
        p = subprocess.run(args, cwd=cwd, capture_output=True, timeout=30,
                           encoding="utf-8", errors="replace", stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as exc:
        return False, str(exc)
    if p.returncode:
        return False, f"exit {p.returncode}: {(p.stderr or p.stdout).strip()}"
    return True, p.stdout.strip()


def tool(name):
    found = shutil.which(name)
    if found:
        return os.path.abspath(found)
    local = Path.home() / ".cargo" / "bin" / (name + EXE)
    return str(local) if local.is_file() else name


def windows_tools():
    base = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    locator = base / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    ok, root = execute(locator, "-latest", "-products", "*", "-requires",
                       "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                       "-property", "installationPath", "-utf8")
    dirs = [Path(os.environ["VCToolsInstallDir"])] if os.getenv("VCToolsInstallDir") else []
    if ok and root:
        dirs.extend(sorted((Path(root) / "VC/Tools/MSVC").glob("*"), reverse=True))
    for directory in dirs:
        binaries = directory / "bin/Hostx64/x64"
        if all((binaries / f).is_file() for f in ("cl.exe", "link.exe")):
            yield "MSVC x64 cl/link", True, directory.name
            break
    else:
        yield "MSVC x64 cl/link", False, "Check vswhere or VCToolsInstallDir"

    kits = Path(os.getenv("WindowsSdkDir") or base / "Windows Kits/10")
    found = []
    for headers in (kits / "Include").glob("*"):
        libs = kits / "Lib" / headers.name
        if all(p.is_file() for p in (headers / "um/Windows.h", headers / "ucrt/stdio.h",
                                      libs / "um/x64/kernel32.lib", libs / "ucrt/x64/ucrt.lib")):
            found.append(headers.name)
    yield "Windows SDK + UCRT x64", bool(found), sorted(found)


def linux_tools(tmp):
    for name, args in (("cc", ["--version"]), ("ld", ["--version"]),
                       ("pkg-config", ["--version"]), ("pkg-config", ["--modversion", "openssl"])):
        ok, output = execute(name, *args)
        yield " ".join([name] + args), ok, output.split("\n")[0]
    source = tmp / "tls.c"
    source.write_text("#include <openssl/ssl.h>\nint main(void){return TLS_method()==0;}\n",
                      encoding="ascii")
    binary = tmp / "tls"
    ok, output = execute("cc", source, "-o", binary, "-lssl", "-lcrypto", cwd=tmp)
    if ok:
        ok, output = execute(binary, cwd=tmp)
    yield "OpenSSL headers + link + run", ok, output[-800:]
    ok, output = execute("getconf", "GNU_LIBC_VERSION")
    yield "glibc", ok and output.startswith("glibc "), output


def build_checks(tmp, target):
    rustc = tool("rustc")
    ok, text = execute(rustc, "-vV")
    yield "rustc host", ok and f"host: {target}" in text.splitlines(), text
    ok, text = execute(tool("cargo"), "--version")
    yield "cargo", ok, text
    if WINDOWS:
        yield from windows_tools()
    elif sys.platform == "linux":
        yield from linux_tools(tmp)
    if target:
        source = tmp / "link.rs"
        source.write_text('fn main(){println!("linked");}\n', encoding="ascii")
        binary = tmp / ("link_probe" + EXE)
        ok, text = execute(rustc, "--target", target, source, "-o", binary, cwd=tmp)
        if ok:
            ok, text = execute(binary, cwd=tmp)
        yield "native Rust link + run", ok and text == "linked", text[-800:]


def host_checks(tmp, directory):
    compiler, host = (directory / (name + EXE) for name in ("x", "xhost"))
    for binary in (compiler, host):
        yield binary.name, binary.is_file(), str(binary)
    if not compiler.is_file() or not host.is_file():
        return
    source = tmp / "smoke.x"
    source.write_text("/// Probe.\nstrand Check @1 {\n    /// Echo.\n"
                      "    tool echo(n: I64) -> I64 {\n        return n\n    }\n}\n", encoding="ascii")
    dest = tmp / "images"
    ok, text = execute(compiler, "build", source, "--offline", "--out", dest, cwd=tmp)
    linker = "X_RUST_LLD" if os.getenv("X_RUST_LLD") else "internal"
    yield "XIR 0.2 -> PE", ok, linker if ok else text[-800:]
    if ok:
        ok, text = execute(host, dest / "smoke.Check.xs", "--call-json", '1.echo={"n":7}', cwd=tmp)
        yield "xhost ABI v6", ok and "1.echo = 7" in text.splitlines(), text[-800:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, help="trusted directory containing x and xhost")
    parser.add_argument("--host-only", action="store_true", help="skip the Rust build toolchain")
    args = parser.parse_args()
    if args.host_only and not args.bin:
        parser.error("--host-only requires --bin")
    target = TARGETS.get(sys.platform)
    arch = platform.machine().lower()
    bits = struct.calcsize("P") * 8
    checks = [("target", bool(target) and arch in ("amd64", "x86_64") and bits == 64,
               dict(target=target, arch=arch, bits=bits, release=platform.release(),
                    wsl="microsoft" in platform.release().lower()))]
    with tempfile.TemporaryDirectory(prefix="x-probe-") as d:
        tmp = Path(d).resolve()
        if not args.host_only:
            checks.extend(build_checks(tmp, target))
        if args.bin:
            checks.extend(host_checks(tmp, args.bin.resolve()))
    print(json.dumps([dict(name=n, ok=ok, detail=v) for n, ok, v in checks], indent=2))
    return 0 if all(ok for _, ok, _ in checks) else 1


if __name__ == "__main__":
    sys.exit(main())
