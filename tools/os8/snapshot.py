"""L34. Observe two offline builds and competing commits in an isolated store."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile

# 输出接到管道时，Windows 默认用系统编码，编译器的中文报错写不出来。
sys.stdout.reconfigure(encoding="utf-8")

ROOT = Path(__file__).resolve().parents[2]
BIN = ROOT / "target/debug"
EXT = ".exe" if os.name == "nt" else ""


def archive(body):
    # Literal PackBits blocks let us vary framing independently of the X writer.
    chunks = [body[i:i + 128] for i in range(0, len(body), 128)]
    return (b"XKV2XAR1" + hashlib.sha256(body).digest()
            + b"".join(bytes([len(chunk) - 1]) + chunk for chunk in chunks))


def boundaries(published, run, image):
    original = published.read_bytes()
    prefix = b"8:revision,1:0,"
    full = prefix + b"".join(b"4:k%03d,0:," % i for i in range(127))
    try:
        published.write_bytes(archive(full))
        result = run(image, "snapshot")
        result.check_returncode()
        if len(json.loads(result.stdout)["rows"]) != 127:
            raise RuntimeError("boundary row lost")
        for reason, sample in [
            ("row count", archive(full + b"4:k127,0:,")),
            ("path", archive(prefix + b"4:../x,0:,")),
            ("field", archive(prefix + b"1:x,9:a,")),
            ("duplicate", archive(prefix + b"1:x,0:,1:x,0:,")),
            ("truncated", archive(prefix)[:-1]),
            ("expanded", b"XKV2XAR1" + hashlib.sha256(b"x" * 1048577).digest()
             + b"\x81x" * 8192 + b"\x00x"),
            ("packed", b"x" * 2097193),
        ]:
            published.write_bytes(sample)
            result = run(image, "snapshot")
            error = b"input exceeds budget" if reason == "packed" else b"extension snapshot:"
            if (result.returncode != 1 or error not in result.stderr
                    or result.stdout or published.read_bytes() != sample):
                raise RuntimeError(reason, result.returncode, result.stderr[:160])
    finally:
        published.write_bytes(original)
    print("127 records read, 7 invalid archives rejected")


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
    boundaries(published, run, new)
    pending.mkdir()
    if not run(old, "commit", "1", changes=[dict(key="next", value="")]).returncode or read(new) != before:
        raise RuntimeError("staging failure not isolated")
    pending.rmdir()
    if os.name == "posix":
        p = subprocess.run(["prlimit", "--fsize=16:16", "--", BIN / "examples/snapshot",
                            old, db, "commit", "1"], input=b'[{"key":"short","value":""}]',
                           capture_output=True, timeout=40)
        if (p.returncode != -signal.SIGXFSZ or not pending.is_file()
                or pending.stat().st_size != 16 or published.read_bytes() != intact
                or read(new) != before):
            raise RuntimeError("short write", p.returncode, p.stderr[:160])
        print("writer stopped after 16 bytes, published revision unchanged")
    for key in ("../escape", "a" * 101):
        if run(new, "commit", "1", changes=[dict(key=key, value="")]).returncode == 0:
            raise RuntimeError("invalid key accepted")
        if published.read_bytes() != intact:
            raise RuntimeError("failed commit replaced snapshot")
    run(new, "commit", "1", changes=[dict(key="next", value="")]).check_returncode()
    if pending.exists() or read(old) != read(new) or read(old)["revision"] != 2:
        raise RuntimeError("old build cannot read updated data")
    print("recovered", read(old))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        observe(Path(tmp))
