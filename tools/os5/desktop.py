"""Inspect fixed OS library exports and run X policies with no desktop session."""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
WIN = sys.platform == "win32"
EXPORTS = {
    "user32.dll": "CreateWindowExW GetDpiForWindow",
    "imm32.dll": "ImmGetContext ImmGetCompositionStringW",
    "UIAutomationCore.dll": "UiaReturnRawElementProvider",
    "oleacc.dll": "AccessibleObjectFromWindow",
    "WebView2Loader.dll": "CreateCoreWebView2EnvironmentWithOptions",
} if WIN else {
    "libgtk-3.so.0": "gtk_init_check gtk_im_context_filter_keypress",
    "libgtk-4.so.1": "gtk_init_check gtk_im_context_filter_keypress",
    "libX11.so.6": "XOpenIM Xutf8LookupString",
    "libwayland-client.so.0": "wl_display_connect wl_display_dispatch",
    "libatspi.so.0": "atspi_init",
    "libibus-1.0.so.5": "ibus_init",
    "libwebkit2gtk-4.1.so.0": "webkit_web_view_new",
    "libwebkitgtk-6.0.so.4": "webkit_web_view_new",
}


def inspect(name):
    symbols = EXPORTS[name]
    try:
        if WIN:
            lib = ctypes.WinDLL(name, winmode=0x800)  # System32 only
        else:
            lib = ctypes.CDLL(str(Path("/usr/lib/x86_64-linux-gnu") / name))
    except OSError:
        return "unavailable"
    missing = [s for s in symbols.split() if not hasattr(lib, s)]
    return {"missing": missing} if missing else "exports_present"


def main():
    env = os.environ.copy()
    for k in ("LD_LIBRARY_PATH", "LD_PRELOAD", "LD_AUDIT", "WAYLAND_SOCKET",
              "DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(k, None)
    result = {}
    for lib in EXPORTS:
        data = subprocess.check_output([sys.executable, "-B", __file__, lib],
                                       env=env, timeout=8, stdin=subprocess.DEVNULL)
        result[lib] = json.loads(data)
    x = ROOT / "target/debug" / ("x.exe" if WIN else "x")
    cases = {"editor": {"id": 1}, "pages": {"left": {"id": 1, "generation": 1},
                                            "right": {"id": 2, "generation": 1}}}
    for name, args in cases.items():
        data = subprocess.check_output([x, "run", HERE / "offline.x", name,
                                        "--json", json.dumps(args)], env=env, timeout=30)
        if json.loads(data) is not True:
            raise RuntimeError(name)
        result[name] = True
    return result


if __name__ == "__main__":
    print(json.dumps(inspect(sys.argv[1]) if len(sys.argv) == 2 else main(), sort_keys=True))
