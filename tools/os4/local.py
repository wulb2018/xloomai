"""Exercise host-owned paired IPC endpoints and a bounded temporary file view."""
import base64
import json
import subprocess
import sys
from host import build, measure


def observe(d):
    exe = build(d, "local")
    if "--identities" in sys.argv:
        previous = []
        for uid in (65534, 65533):
            command = [
                "bwrap", "--die-with-parent", "--unshare-net", "--unshare-pid", "--unshare-ipc",
                "--unshare-uts", "--clearenv", "--setenv", "PATH", "/usr/bin",
                "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib",
                "--symlink", "usr/lib64", "/lib64", "--dev", "/dev", "--proc", "/proc",
                "--ro-bind", exe, "/probe", "--perms", "1777", "--tmpfs", "/tmp",
                "--perms", "1777", "--tmpfs", "/work", "--chdir", "/work",
            ]
            for name in ("local.Probe.xs", "local.Probe.tools.json"):
                command.extend(["--ro-bind", d / name, "/work/" + name])
            command.extend(["setpriv", "--no-new-privs", "--clear-groups", "--reuid", str(uid),
                            "--regid", str(uid), "/probe", "--identities", *previous])
            raw = subprocess.check_output(command, stdin=subprocess.DEVNULL, timeout=30)
            subject, report = map(json.loads, raw.splitlines())
            if base64.b64decode(subject, validate=True) != uid.to_bytes(4, "little"):
                raise RuntimeError("unexpected kernel identity")
            previous = [subject]
        return dict(report, identities=2, foreign_rejected=True, partial="unexpected_eof")
    return json.loads(subprocess.check_output([exe], cwd=d, stdin=subprocess.DEVNULL, timeout=25))


if __name__ == "__main__":
    measure("local", observe)
