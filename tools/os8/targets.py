"""Read-only build prerequisite inventory. Never load or sign anything."""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess


def windows():
    kits = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits/10"
    files = {
        "kernel_headers": "Include/*/km/ntddk.h",
        "kernel_import": "Lib/*/km/x64/ntoskrnl.lib",
        "signing_tool": "bin/*/x64/signtool.exe",
        "catalog_tool": "bin/*/x86/Inf2Cat.exe",
        "debugger": "Debuggers/x64/kd.exe",
    }
    return {key: sorted(str(p.relative_to(kits).as_posix()) for p in kits.glob(pattern)
                        if p.is_file()) for key, pattern in files.items()}


def linux():
    release = platform.release()
    build = Path("/lib/modules") / release / "build"
    config = build / ".config"
    flags = {}
    if config.is_file():
        lines = config.read_text(encoding="ascii", errors="replace").splitlines()
        for key in ("CONFIG_RUST", "CONFIG_MODULES", "CONFIG_MODULE_SIG",
                    "CONFIG_MODULE_SIG_FORCE", "CONFIG_DEBUG_INFO", "CONFIG_KGDB"):
            flags[key] = next((s.split("=")[1] for s in lines if s.startswith(key + "=")),
                              "off" if f"# {key} is not set" in lines else "unknown")
    return dict(release=release, flags=flags,
                files={f: (build / f).is_file() for f in (
                    "Makefile", "include/generated/utsrelease.h", "Module.symvers",
                    "scripts/sign-file", "rust/kernel/lib.rs", "vmlinux")})


def rust():
    # Use only the active local compiler. No target downloads.
    env = dict(os.environ, RUSTUP_AUTO_INSTALL="0")
    def read(*args):
        return subprocess.check_output(["rustc", *args], text=True, env=env,
                                       timeout=10, stdin=subprocess.DEVNULL).strip()
    targets = set(read("--print", "target-list").splitlines())
    root = Path(read("--print", "sysroot")) / "lib/rustlib"
    return dict(version=read("--version"), targets={
        t: dict(listed=t in targets, core=any((root / t / "lib").glob("libcore-*.rlib")))
        for t in ("x86_64-unknown-none", "aarch64-unknown-none", "thumbv7em-none-eabi",
                  "riscv64imac-unknown-none-elf")})


if __name__ == "__main__":
    commands = ("qemu-system-x86_64", "qemu-system-aarch64", "qemu-system-arm",
                "qemu-system-riscv64", "gdb", "gdb-multiarch", "lldb", "llvm-nm",
                "llvm-readobj", "objdump", "readelf", "ld.lld", "clang", "bindgen")
    print(json.dumps(dict(machine=platform.machine(), compiler=rust(),
                          on_path={cmd: bool(shutil.which(cmd)) for cmd in commands},
                          kit=windows() if os.name == "nt" else linux()), sort_keys=True))
