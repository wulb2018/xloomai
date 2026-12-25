"""Local only. Native calls run in short-lived children; no portal autoactivation."""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import sys

import probe

P, I, U = c.c_void_p, c.c_int, c.c_ulong
LIBS = {"gtk3": "libgtk-3.so.0", "gtk4": "libgtk-4.so.1", "webkit41": "libwebkit2gtk-4.1.so.0",
        "webkit60": "libwebkitgtk-6.0.so.4", "x11": "libX11.so.6", "wayland": "libwayland-client.so.0"}


def bind(lib, name, result, *types):
    func = getattr(lib, name)
    func.argtypes, func.restype = types, result
    return func


def native(kind):
    if kind == "win32":
        lib = c.WinDLL("user32", winmode=0x800)
        create = bind(lib, "CreateWindowExW", P, U, c.c_wchar_p, c.c_wchar_p, U, I, I, I, I, P, P, P, P)
        window = create(0, "STATIC", "", 0x80000000, 0, 0, 16, 16, None, None, None, None)
        if not window:
            return "creation_failed"
        try:
            good = bind(lib, "IsWindow", I, P)(window) and not bind(lib, "IsWindowVisible", I, P)(window)
        finally:
            closed = bind(lib, "DestroyWindow", I, P)(window)
        return "hidden_created_destroyed" if good and closed else "failed"
    path = Path("/usr/lib/x86_64-linux-gnu") / LIBS[kind]
    if not path.is_file():
        return "missing_at_system_path"
    lib = c.CDLL(str(path))
    if kind == "wayland":
        display = bind(lib, "wl_display_connect", P, c.c_char_p)(os.environ["WAYLAND_DISPLAY"].encode())
        if not display:
            return "no_display"
        try:
            return "roundtrip" if bind(lib, "wl_display_roundtrip", I, P)(display) >= 0 else "failed"
        finally:
            bind(lib, "wl_display_disconnect", None, P)(display)
    if kind != "x11":
        return "loaded"
    display = bind(lib, "XOpenDisplay", P, c.c_char_p)(os.environb[b"DISPLAY"])
    if not display:
        return "no_display"
    try:
        root = bind(lib, "XDefaultRootWindow", U, P)(display)
        create = bind(lib, "XCreateSimpleWindow", U, P, U, I, I, U, U, U, U, U)
        window = create(display, root, 0, 0, 16, 16, 0, 0, 0)
        if not window:
            return "creation_failed"
        sync = bind(lib, "XSync", I, P, I)
        sync(display, 0)
        bind(lib, "XDestroyWindow", I, P, U)(display, window)
        sync(display, 0)
        return "unmapped_created_destroyed"
    finally:
        bind(lib, "XCloseDisplay", I, P)(display)


def child(kind):
    env = os.environ.copy()
    for key in ("LD_LIBRARY_PATH", "LD_PRELOAD", "LD_AUDIT", "WAYLAND_SOCKET"):
        env.pop(key, None)
    try:
        p = subprocess.run([sys.executable, "-B", __file__, kind], timeout=5, env=env,
                           capture_output=True, stdin=subprocess.DEVNULL)
        return p.stdout.decode().strip() if p.returncode == 0 else "child_failed"
    except subprocess.TimeoutExpired:
        return "timeout"


def inventory():
    if probe.WIN:
        return dict(desktop=probe.windows()["input_desktop"], win32=child("win32"))
    info = probe.linux()
    result = {k: info[k] for k in ("session", "environment", "probes", "packages")}
    result["portal"] = "no_session_bus"
    if info["probes"]["DBUS_SESSION_BUS_ADDRESS"] == "ok":
        status, answer = probe.run("dbus-send", "--session", "--print-reply",
                                   "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus",
                                   "org.freedesktop.DBus.NameHasOwner", "string:org.freedesktop.portal.Desktop")
        result["portal"] = ("owned" if "boolean true" in answer else "not_owned"
                            if "boolean false" in answer else "unknown") if status == "ok" else status
    for kind in LIBS:
        key = {"x11": "DISPLAY", "wayland": "WAYLAND_DISPLAY"}.get(kind)
        result[kind] = ("no_local_display" if key and info["probes"][key] != "connected" else child(kind))
    return result


if __name__ == "__main__":
    if len(sys.argv) == 1:
        print(json.dumps(inventory(), indent=2, sort_keys=True))
    else:
        mode, = sys.argv[1:]
        key = {"x11": "DISPLAY", "wayland": "WAYLAND_DISPLAY"}.get(mode)
        if key and probe.display_endpoint(key) != "connected":
            sys.exit(1)
        print(native(mode))
