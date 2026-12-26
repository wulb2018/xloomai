"""L34. Observe two offline builds and competing commits in an isolated store."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BIN = ROOT / "target/debug"
EXT = ".exe" if os.name == "nt" else ""


def observe(d):
    src = shutil.copytree(ROOT / "spec/extensions", d / "extensions")
    db = d / "db"
    db.mkdir(mode=0o700)

    def build(name, locked=True, reject=False):
        p = subprocess.run([BIN / ("x" + EXT), "build", src / "toolbox", "--offline",
                            *(["--locked"] if locked else []), "--out", d / name],
                           capture_output=True, timeout=45)
        if reject != bool(p.returncode) or p.returncode < 0:
            raise RuntimeError(name, p.stderr)
        if reject:
            if (b"X0151" if name == "missing" else b"--locked") not in p.stderr:
                raise RuntimeError(p.stderr)
            print(name, p.stderr.decode(errors="replace")[:180])
        return d / name / "toolbox.Toolbox.xs"

    old = build("old")
    dep = src / "snapshotdb"
    dep.rename(src / "removed")
    build("missing", reject=True)
    (src / "removed").rename(dep)
    pack = dep / "x.pack"
    pack.write_text(pack.read_text().replace("@1.0.0", "@1.0.1"), encoding="utf8")
    build("stale", reject=True)
    build("refresh", locked=False)
    new = build("new")
    src.rename(d / "detached")

    def run(image, *args, changes=None):
        return subprocess.run([BIN / ("examples/snapshot" + EXT), image, db, *args],
                              input=json.dumps(changes).encode() if changes else b"",
                              capture_output=True, timeout=40)

    def read(image):
        p = run(image, "snapshot")
        p.check_returncode()
        return json.loads(p.stdout)

    run(old, "create").check_returncode()
    pending = db / "snapshot.pending"
    published = db / "snapshot.xkv2"
    pending.write_bytes(b"partial")
    if read(new)["revision"] != 0:
        raise RuntimeError("read uncommitted data")

    def write(i):
        return run([old, new][i % 2], "commit", "0", changes=[dict(key="key" + str(i), value="AAH/")])

    with ThreadPoolExecutor(max_workers=4) as pool:
        result = list(pool.map(write, range(4)))
    wins = [i for i, p in enumerate(result) if p.returncode == 0]
    before = read(old)
    if (len(wins) != 1 or before != read(new) or before["revision"] != 1 or pending.exists()
            or before["rows"] != [dict(name="key" + str(wins[0]), data="AAH/")]):
        raise RuntimeError(wins, before)
    print("winner", wins, before, [p.stderr.decode(errors="replace")[:80] for p in result if p.returncode])
    intact = published.read_bytes()
    for key in ("../escape", "a" * 101):
        if run(new, "commit", "1", changes=[dict(key=key, value="")]).returncode == 0:
            raise RuntimeError("invalid key accepted")
        if published.read_bytes() != intact:
            raise RuntimeError("failed commit replaced snapshot")
    pending.mkdir()
    if not run(old, "commit", "1", changes=[dict(key="next", value="")]).returncode or read(new) != before:
        raise RuntimeError("staging failure not isolated")
    pending.rmdir()
    run(new, "commit", "1", changes=[dict(key="next", value="")]).check_returncode()
    if read(old) != read(new) or read(old)["revision"] != 2:
        raise RuntimeError("old build cannot read updated data")
    print("recovered", read(old))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        observe(Path(tmp))
