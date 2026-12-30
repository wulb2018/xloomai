"""Probe only an extracted temporary copy, never the developer's profile."""
import json
import os
from pathlib import Path
import subprocess
import sys


def probe(folder, desktop):
    windows = os.name == "nt"
    binary = Path(folder).resolve()
    env = {k: os.environ[k] for k in ("SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC") if k in os.environ}
    system = Path(env["SYSTEMROOT"]) / "System32" if windows else "/usr/bin:/bin"
    home = str(Path.cwd())
    env.update(PATH=os.pathsep.join([str(binary), str(system)]), HOME=home, USERPROFILE=home,
               TEMP=home, TMP=home, LOCALAPPDATA=home, APPDATA=home)
    if desktop:
        env.update(X_BUNDLE_BOOT_CHECK="1", WEBVIEW2_USER_DATA_FOLDER=str(Path(home) / "webview"))
        result = subprocess.run([binary / "xstudio.exe"], env=env, timeout=60)
        if result.returncode != 72:
            raise SystemExit(f"hidden IDE check failed: {result.returncode}")
        print("IDE boot OK (72)")
        return

    exe = ".exe" if windows else ""
    command = [binary / ("x" + exe), "test", "hello"]
    output = subprocess.check_output([*command, "--json"], env=env, timeout=60)
    rows = [json.loads(line) for line in output.splitlines()]
    summary = rows[-1]["summary"]
    print(summary, flush=True)
    if (not all(type(summary[k]) is int for k in ("total", "pass", "skip", "fail"))
            or summary["total"] <= 0 or summary["pass"] != summary["total"]
            or summary["skip"] != 0 or summary["fail"] != 0):
        raise SystemExit("incomplete test run")
    tester = binary / ("xtest" + exe)
    hidden = tester.with_suffix(".removed")
    tester.rename(hidden)
    try:
        result = subprocess.run(command, env=env, timeout=60, stdout=subprocess.PIPE)
        if result.returncode != 1:
            raise SystemExit(f"missing xtest: expected exit 1, got {result.returncode}")
        print("missing xtest rejected")
    finally:
        hidden.rename(tester)


if __name__ == "__main__":
    probe(sys.argv[1], sys.argv[2] == "ide")
