"""Exercise the repository's hidden Notebook host, never request desktop input."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
WIN = os.name == "nt"
BIN = ROOT / "target/debug"
EXT = ".exe" if WIN else ""
SOURCE = ROOT / "runtime/core/desktop"


def observe(d, missing_gtk):
    if missing_gtk:
        if WIN:
            raise ValueError("GTK check requires Linux")
        probe = subprocess.run(["/usr/bin/python3", "-I", "-c",
                                "import gi; gi.require_version('Gtk', '3.0')"],
                               capture_output=True, timeout=8)
        if probe.returncode == 0 or b"Namespace Gtk not available" not in probe.stderr:
            raise RuntimeError("expected missing Gtk 3 typelib", probe.stderr)
    subprocess.run([BIN / ("x" + EXT), "build", ROOT / "spec/examples/notebook.x",
                    "--offline", "--out", d], check=True, timeout=30, stdout=subprocess.DEVNULL)
    provider = SOURCE / "native.py"
    if WIN:
        provider = d / "provider.exe"
        compiler = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        subprocess.run([compiler, "/nologo", "/platform:x64", "/target:winexe",
                        "/out:" + str(provider), "/r:System.Windows.Forms.dll",
                        "/r:System.Drawing.dll", "/r:System.Web.Extensions.dll",
                        "/codepage:65001", SOURCE / "Native.cs"], check=True, timeout=45)
    host = BIN / "examples" / ("notebook" + EXT)
    result = {}
    for backend in (["winforms"] if WIN else ["headless", "x11", "wayland"]):
        env = os.environ.copy()
        if not WIN:
            env["GDK_BACKEND"] = "x11" if backend == "headless" else backend
            if backend != "x11":
                env.pop("DISPLAY", None)
            if backend != "wayland":
                env.pop("WAYLAND_DISPLAY", None)
            if backend == "headless":
                env.pop("DBUS_SESSION_BUS_ADDRESS", None)
        p = subprocess.run([host, d / "notebook.Notebook.xs", provider, "--hidden-check"],
                           cwd=d, env=env, capture_output=True, stdin=subprocess.DEVNULL, timeout=35)
        if backend == "headless" or missing_gtk:
            error = json.loads(json.loads(p.stderr.decode().strip().removeprefix("Error: ")))["err"]
            if (not p.returncode or error["operation"] != "gui.open"
                    or error["kind"] != {"other": {"name": "no_desktop"}}):
                raise RuntimeError(p.stderr)
            result[backend] = "no_desktop"
        elif p.returncode:
            raise RuntimeError(backend, p.stderr)
        else:
            result[backend] = "two_windows_drained"
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--expect-missing-gtk", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
        print(json.dumps(observe(Path(temp), args.expect_missing_gtk)))
