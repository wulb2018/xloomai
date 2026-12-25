"""Feed real X snapshots to the offline CLI with no directory permissions."""
import base64
import json
from pathlib import Path
import subprocess
import tempfile

from streams import build, ROOT, WIN, EXT


def check(ok, evidence):
    if not ok:
        raise ValueError(evidence)


def observe(d):
    exe = build(d, "listings", files=True)
    outside = d / "outside"
    outside.write_bytes(b"not granted")
    report = json.loads(subprocess.check_output([exe], cwd=d, timeout=22, stdin=subprocess.DEVNULL))
    first, batch = report["before"], report["batch"]
    base, current = batch["baseline"], batch["current"]
    check(first["epoch"] != base["epoch"] == current["epoch"], "epochs")
    check([batch[k] for k in ("first", "second", "tail")] == ["overflow", "overflow", "timeout"],
          {k: batch[k] for k in ("first", "second", "tail")})

    def snapshot():
        files = [outside, d / "saved-away", d / "saved-slot", *(d / "granted").iterdir()]
        return {p: (p.stat().st_ino, p.read_bytes()) for p in files}
    original = snapshot()
    check(len(original) == 12 and original[outside][1] == b"not granted" and
          original[d / "saved-slot"][1] == b"old" and original[d / "saved-away"][1] == b"keep",
          "scratch tree")

    def cli(method, expected_status=0, **args):
        cmd = [ROOT / "target/debug" / ("x" + EXT), "run", ROOT / "spec/examples/changes.x",
               method, "--json", json.dumps(args, separators=(",", ":"))]
        result = subprocess.run(cmd, cwd=d, capture_output=True, stdin=subprocess.DEVNULL, timeout=20)
        check(result.returncode == expected_status and b"\x1b" not in result.stdout,
              (result.returncode, result.stdout[:300], result.stderr[:300]))
        check(snapshot() == original, "unexpected mutation")
        return json.loads(result.stdout)

    def name(text):
        if WIN:
            return {"windows": {"units": list(map(ord, text))}}
        return {"linux": {"data": base64.b64encode(text.encode()).decode()}}
    raw = {"windows": {"units": [109, 55296]}} if WIN else {"linux": {"data": "bf8="}}
    offline = cli("compare", baseline=first, current=base)
    check(offline == {"ok": dict(added=[name("extra")], missing=[name("away")],
                                 modified=[raw], conflicts=[])}, offline)
    pending = dict(sequence=base["sequence"], first_ms=None, last_ms=None)
    for hint in (batch["first"], batch["second"]):
        check(cli("decide", pending=pending, hint=hint, now_ms=0) == "rescan", hint)
    changes = cli("compare", baseline=base, current=current)["ok"]
    check(changes["conflicts"] == [name("slot")] and not changes["missing"] and
          not changes["modified"] and len(changes["added"]) == 6 and
          all(name(f"item{i}") in changes["added"] for i in range(6)), changes)
    other_id = first["entries"][0]["info"]["identity"]
    check(other_id and other_id != base["root"], "distinct identity")
    for field, value, error in [("complete", False, "incomplete"), ("root", other_id, "root_changed")]:
        actual = cli("compare", expected_status=1, baseline=base, current=dict(current, **{field: value}))
        check(actual == {"err": error}, actual)
    return dict(raw=raw, offline=offline["ok"], conflicts=changes["conflicts"],
                added=len(changes["added"]), overflow=2, tail=batch["tail"], unchanged=len(original))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="listings-") as tmp:
        print(json.dumps(observe(Path(tmp))))
