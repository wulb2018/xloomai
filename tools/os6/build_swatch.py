"""Build the offline Linux window probe into a new directory."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "os4"))
import host


def main():
    if len(sys.argv) != 2 or sys.platform != "linux":
        sys.exit("Linux: python3 build_swatch.py NEW_DIRECTORY")
    dest = Path(sys.argv[1])
    dest.mkdir()
    with tempfile.TemporaryDirectory(prefix="window-", dir=host.ROOT / "target") as tmp:
        d = Path(tmp)
        exe = host.build(d, "swatch", HERE / "swatch.x", host_dir=HERE)
        for suffix in ("xs", "tools.json"):
            shutil.copy2(d / ("swatch.Client." + suffix), dest)
        shutil.copy2(exe, dest / "swatch")
        subprocess.run(["strip", dest / "swatch"], check=True)
        shutil.copy2(HERE / "swatch.py", dest / "run")


if __name__ == "__main__":
    main()
