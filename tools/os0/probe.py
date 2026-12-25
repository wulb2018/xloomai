"""OS0 local inventory. Only emit typed facts, never process output or paths."""
import ctypes
import hashlib
import json
import os
import platform
import re
import shutil
import socket
import subprocess
import sys
from pathlib import Path

NA, UNKNOWN, MISSING = "not_applicable", "untested", "missing"
WIN = sys.platform == "win32"
TARGETS = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu")
VERSION = r"[0-9]+(?:\.[0-9]+){1,4}"


def run(*args):
    if not shutil.which(args[0]):
        return MISSING, ""
    try:
        p = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True,
                           timeout=5, check=False)
        return ("ok" if not p.returncode else "failed"), p.stdout.decode("utf8", "replace")
    except (OSError, subprocess.TimeoutExpired):
        return UNKNOWN, ""


def version(*args):
    status, out = run(*args)
    if status != "ok":
        return status
    match = re.search(VERSION, out)
    return match[0] if match else UNKNOWN


def file_hash(path):
    try:
        return hashlib.sha256(path.read_bytes()).hexdigest()
    except FileNotFoundError:
        return MISSING
    except OSError:
        return UNKNOWN


def rust():
    state, info = run("rustc", "-vV")
    host = next((t for t in TARGETS if "host: " + t in info), UNKNOWN)
    result = dict(rustc=version("rustc", "-V"), cargo=version("cargo", "-V"),
                  host=host if state == "ok" else state, targets=dict.fromkeys(TARGETS, UNKNOWN),
                  std_html_sha256=UNKNOWN, std_lib_rs_sha256=UNKNOWN)
    status, root = run("rustc", "--print", "sysroot")
    if status != "ok" or not Path(root.strip()).is_absolute():
        return result
    base = Path(root.strip())
    libs = base / "lib/rustlib"
    result["std_html_sha256"] = file_hash(base / "share/doc/rust/html/std/index.html")
    result["std_lib_rs_sha256"] = file_hash(libs / "src/rust/library/std/src/lib.rs")
    for target in TARGETS:
        status, cfg = run("rustc", "--print", "cfg", "--target", target)
        result["targets"][target] = {
            "std": "present" if any((libs / target / "lib").glob("libstd-*.rlib")) else MISSING,
            "cfg": sorted(line for line in cfg.splitlines() if re.fullmatch(
                r'target_(?:arch|os|family|env|vendor|pointer_width|endian|abi)="[a-z0-9_]*"', line
            )) if status == "ok" else status,
        }
    return result


def windows():
    user = ctypes.WinDLL("user32")
    user.OpenInputDesktop.restype = ctypes.c_void_p
    desktop = user.OpenInputDesktop(0, False, 1)  # DESKTOP_READOBJECTS
    if desktop:
        user.CloseDesktop(ctypes.c_void_p(desktop))
    kits = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)"))
    sdk = kits / "Windows Kits/10/Include"
    headers = sorted((p.name for p in sdk.glob("*") if re.fullmatch(VERSION, p.name)
                      and (p / "um/Windows.h").is_file()), key=lambda s: list(map(int, s.split("."))))
    vswhere = kits / "Microsoft Visual Studio/Installer/vswhere.exe"
    return dict(input_desktop="accessible" if desktop else "unavailable",
                sdk_headers_default=headers or MISSING,
                vs_with_cpp=version(str(vswhere), "-latest", "-products", "*", "-requires",
                                    "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                                    "-property", "installationVersion"),
                webview2_runtime=UNKNOWN)


def package(name):
    status, _ = run("pkg-config", "--exists", name)
    if status == "failed":
        return MISSING
    return version("pkg-config", "--modversion", name) if status == "ok" else UNKNOWN


def display_endpoint(key):
    """Only connect to conventional local display sockets. Never send credentials."""
    value = os.environ.get(key)
    if not value:
        return MISSING
    if key == "DISPLAY":
        match = re.fullmatch(r":(\d{1,5})(?:\.\d+)?", value)
        if not match:
            return UNKNOWN
        path = Path("/tmp/.X11-unix") / ("X" + match[1])
    else:
        root = Path(os.environ.get("XDG_RUNTIME_DIR", ""))
        if not root.is_absolute() or not re.fullmatch(r"wayland-\d+", value):
            return UNKNOWN
        path = root / value
    try:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(1)
            client.connect(str(path))
        return "connected"
    except FileNotFoundError:
        return MISSING
    except OSError:
        return "failed"


def linux():
    try:
        data = platform.freedesktop_os_release()
    except OSError:
        data = {}
    distro = data.get("ID", "")
    release = data.get("VERSION_ID", "")
    kernel = platform.release().lower()
    wsl = "microsoft" in kernel or "wsl" in kernel or Path("/proc/sys/fs/binfmt_misc/WSLInterop").exists()
    flags = {key: bool(os.environ.get(key)) for key in (
        "DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "PULSE_SERVER")}
    # Never invoke dbus autolaunch or infer usable graphics from a variable.
    checks = {key: display_endpoint(key) for key in ("DISPLAY", "WAYLAND_DISPLAY")}
    bus = os.environ.get("DBUS_SESSION_BUS_ADDRESS", "")
    ping = UNKNOWN if bus else MISSING
    if bus.startswith("unix:") and ";" not in bus and shutil.which("dbus-send"):
        ping = run("dbus-send", "--session", "--print-reply", "--dest=org.freedesktop.DBus",
                   "/org/freedesktop/DBus", "org.freedesktop.DBus.Peer.Ping")[0]
    checks["DBUS_SESSION_BUS_ADDRESS"] = ping
    display = "headless" if not (flags["DISPLAY"] or flags["WAYLAND_DISPLAY"]) else "advertised"
    if "connected" in checks.values():
        display = "socket_connected"
    container = any(Path(p).exists() for p in ("/.dockerenv", "/run/.containerenv"))
    packages = ("openssl", "gtk+-3.0", "gtk4", "webkit2gtk-4.1", "webkitgtk-6.0",
                "libpipewire-0.3", "libsecret-1", "x11", "wayland-client", "alsa", "libpulse")
    return dict(distro=distro if re.fullmatch("[a-z0-9_-]{1,32}", distro) else UNKNOWN,
                release=release if re.fullmatch(VERSION, release) else UNKNOWN,
                kernel=kernel.split("-")[0] if re.fullmatch(VERSION, kernel.split("-")[0]) else UNKNOWN,
                glibc=version("getconf", "GNU_LIBC_VERSION"), wsl=wsl,
                wslg_mount=Path("/mnt/wslg").is_dir() if wsl else NA,
                container_marker=container,
                environment="container" if container else "wsl" if wsl else "native_candidate",
                session=display, advertised=flags, probes=checks,
                pkg_config=version("pkg-config", "--version"),
                packages={p: package(p) for p in packages})


def main():
    if not WIN and sys.platform != "linux":
        sys.exit("Supported systems: Windows and Linux")
    machine = platform.machine().lower()
    result = dict(schema=1, os=platform.system(),
                  arch="x86_64" if machine in ("x86_64", "amd64") else "other",
                  logical_cpus=os.cpu_count(), python=platform.python_version(),
                  rust=rust(), linux=NA if WIN else linux(), windows=windows() if WIN else NA,
                  window_smoke=UNKNOWN, audio_device=UNKNOWN)
    if WIN:
        v = sys.getwindowsversion()
        result["windows"]["version"] = f"{v.major}.{v.minor}.{v.build}"
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
