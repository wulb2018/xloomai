"""Build a local std-only probe, run twice in fresh private directories, print JSON."""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve()
WIN = sys.platform == "win32"


def environment(folder):
    if WIN:
        if ctypes.windll.shell32.IsUserAnAdmin():
            sys.exit("use a non-elevated Windows token")
        volume = ctypes.create_unicode_buffer(261)
        fs = ctypes.create_unicode_buffer(64)
        kernel = ctypes.windll.kernel32
        if not kernel.GetVolumePathNameW(str(folder), volume, len(volume)):
            raise ctypes.WinError()
        if kernel.GetDriveTypeW(volume.value) != 3:
            sys.exit("a fixed local drive is required")
        if not kernel.GetVolumeInformationW(volume.value, None, 0, None, None, None, fs, len(fs)):
            raise ctypes.WinError()
        return {"filesystem": fs.value, "elevated": False}
    caps = next(line.split()[1] for line in Path("/proc/self/status").read_text().splitlines()
                if line.startswith("CapEff:"))
    if os.geteuid() == 0 or int(caps, 16):
        sys.exit("use a non-root process without effective capabilities")
    fs = subprocess.check_output(["findmnt", "-n", "-T", str(folder), "-o", "FSTYPE"], text=True).strip()
    if fs not in {"ext4", "btrfs", "xfs", "tmpfs"}:
        sys.exit("expected a local Linux filesystem")
    return {"filesystem": fs, "root": False, "effective_capabilities": False,
            "wsl": "microsoft" in os.uname().release.lower()}


def measure(exe, base):
    with tempfile.TemporaryDirectory(dir=base) as work:
        report = {"environment": environment(work)}
        result = subprocess.run([exe], cwd=work, capture_output=True, timeout=20, text=True)
        if result.returncode:
            sys.exit("probe failed: " + result.stderr.strip())
        section = None
        for line in result.stdout.splitlines():
            key, raw = line.split("\t", 1)
            value = json.loads(raw)
            if key == "section":
                section = value
                report[section] = {}
            else:
                report[section][key] = value
    return report


def main(compiler):
    version = subprocess.check_output([compiler, "-vV"], text=True)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    if fields["host"] != ("x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"):
        sys.exit("unexpected compiler host")
    base = HERE.parents[2] / "target" if WIN else Path("/var/tmp")
    if WIN:
        base.mkdir(exist_ok=True)
        environment(base)
    with tempfile.TemporaryDirectory(dir=base) as build:
        exe = Path(build) / ("probe.exe" if WIN else "probe")
        subprocess.run([compiler, "--edition=2021", "-Dwarnings", str(HERE.with_suffix(".rs")),
                        "-o", str(exe)], check=True)
        if not WIN and os.geteuid() == 0:
            # Only the existing compiler needs the default WSL identity. Drop privileges
            # before the child creates either data directory. Build remains non-writable.
            Path(build).chmod(0o711)
            exe.chmod(0o755)
            cmd = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                   "--no-new-privs", sys.executable, "-I", "-B", str(HERE), "--measure", str(exe)]
            report = json.loads(subprocess.check_output(cmd))
        else:
            report = twice(exe, base)
    report.update(rustc=fields["release"], commit=fields["commit-hash"], target=fields["host"])
    print(json.dumps(report, indent=2, sort_keys=True))


def twice(exe, base):
    report = measure(exe, base)
    if report != measure(exe, base):
        sys.exit("two fresh directories gave different results")
    return report


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--measure" and not WIN:
        print(json.dumps(twice(Path(sys.argv[2]), Path("/var/tmp"))))
    elif len(sys.argv) == 2:
        main(sys.argv[1])
    else:
        sys.exit("files.py PATH_TO_LOCAL_RUSTC")
