"""Build the OS8 observation host and run in a private temporary directory."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "os4"))
from host import build, measure


def isolated(package):
    caps = ["-p", "MemoryMax=192M", "-p", "TasksMax=96"]
    runner = ["systemd-run", "--quiet", "--collect", *caps]
    service = [*runner, "--wait", "--pipe", "-p", "DynamicUser=yes", "-p", "PrivateNetwork=yes",
               "-p", "CPUQuota=20%", "-p", "RuntimeMaxSec=40",
               "-p", f"BindReadOnlyPaths={package}:/opt/l30", "/bin/sh", "-ec",
               'cd "$(mktemp -d)"; test "$(id -u)" != 0; ln -s /opt/l30/observe.* .; exec /opt/l30/observe']
    container = [*runner, "--scope", "-p", "CPUQuota=15%", "bwrap", "--die-with-parent",
                 "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--unshare-net",
                 "--clearenv", "--setenv", "PATH", "/usr/bin", "--ro-bind", "/usr", "/usr",
                 "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
                 "--symlink", "usr/bin", "/bin", "--proc", "/proc", "--dev", "/dev"]
    for directory in ("/sys", "/sys/fs", "/sys/devices", "/sys/devices/system",
                      "/sys/devices/system/cpu"):
        container.extend(["--perms", "0755", "--dir", directory])
    for path in ("/sys/devices/system/cpu/online", "/sys/fs/cgroup"):
        container.extend(["--ro-bind", path, path])
    container.extend(["--ro-bind", package, "/job", "--perms", "1777", "--tmpfs", "/tmp",
                      "--perms", "1777", "--tmpfs", "/work", "--chdir", "/work",
                      "setpriv", "--no-new-privs", "--reuid=65534", "--regid=65534",
                      "--clear-groups", "/bin/sh", "-ec", "ln -s /job/observe.* .; exec /job/observe"])
    results = {}
    for label, cmd, quota in (("service", service, 200), ("container", container, 150)):
        result = json.loads(subprocess.check_output(cmd, stdin=subprocess.DEVNULL, timeout=50))
        if result["limits"] != f"Finite(33554432)/Finite({quota})/Finite(16)":
            raise RuntimeError(label, "check parent cgroup limits", result)
        results[label] = result
    return results


def observe(d):
    exe = build(d, "observe", HERE / "observe.x", host_dir=HERE)
    if "--isolated" in sys.argv:
        package = d / "package"
        package.mkdir()
        shutil.copy2(exe, package / "observe")
        for name in ("observe.Service", "observe.Serial"):
            for suffix in (".xs", ".tools.json"):
                shutil.copy2(d / (name + suffix), package)
        return isolated(package)
    return json.loads(subprocess.check_output([exe], cwd=d, timeout=45,
                                              stdin=subprocess.DEVNULL))


if __name__ == "__main__":
    measure("observe", observe)
