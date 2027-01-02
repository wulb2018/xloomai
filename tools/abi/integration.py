"""Compare real X hosts with the hand-written 168/174/180/186 references."""
import base64
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

ABI = Path(__file__).resolve().parent
ROOT = ABI.parents[1]
NATIVE = ROOT / "runtime/core/native"
SYSTEM = "windows" if sys.platform == "win32" else "linux"
EMPTY = "GrantCounts { open: 0, undo_only: 0, draining: 0, work: 0 }"


def check(ok, evidence):
    if not ok:
        raise ValueError(evidence)


def run(script, *args):
    result = subprocess.run([sys.executable, "-B", script, *args], cwd=ROOT, timeout=900,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = result.stdout.decode("utf8", errors="replace")
    check(result.returncode == 0, (script, text[-2000:]))
    return text.splitlines()


def reference(name):
    return json.loads((ABI / name).read_bytes())


def callbacks():
    compiler = (subprocess.check_output(["rustup", "which", "rustc"], text=True).strip()
                if shutil.which("rustup") else shutil.which("rustc"))
    check(compiler, "rustc")
    for name in ("dynamic", "lifetime"):
        live = json.loads("\n".join(run(ABI / (name + ".py"), compiler)))
        expected = reference(f"{name}-{SYSTEM}.json")
        check(live == expected, (name, "reference changed", live.get("rustc")))
    oracle = reference(f"embedded/{SYSTEM}.json")
    lines = run(NATIVE / "reverse.py")
    values = []
    for item in oracle["actions"]:
        values.append("value {slot} {tool} {argument} {result}".format(**item))
    check([s for s in lines if s.startswith("value ")] == values, "180 actions")
    for key, prefix, fmt in [
        ("statuses", "status ", "{}"),
        ("counts", "counts ", "{live} {woven} {rejected} {calls} {cleaned}"),
    ]:
        expected = [prefix + name + " " + (fmt.format(**v) if isinstance(v, dict) else fmt.format(v))
                    for name, v in oracle[key].items()]
        check(sorted(s for s in lines if s.startswith(prefix)) == sorted(expected), key)
    trace = ["queued=0 overflow=2", "packet=[7, 0, 255, 128]", "X result=Some(Number(32))",
             "late=1 end=Some(Stopped)", "reweave return=Err(Closed) end=Some(Stopped) repeat=None",
             "old=Err(Closed) fresh=Ok(None)", "last=Ok(Some(12))",
             "terminal=Some(Completed) repeat=None", "foreign 2 -1"]
    check(lines[-len(trace):] == trace, lines[-len(trace):])
    return dict(actions=len(values), statuses=len(oracle["statuses"]), end=oracle["counts"]["end"],
                blocked=live["blocked"]["killed_and_reaped"], trace=trace)


def database():
    baseline = reference(f"sqlite/{SYSTEM}.json")
    direct = json.loads("\n".join(run(ABI / "sqlite/probe.py")))
    check(direct == baseline, "186 snapshot changed")
    info = direct["system"]
    check(len(set(info["required"])) == 25, info)
    obs = direct["observed"]
    lines = run(NATIVE / "sqlite/run.py")
    check(f'{info["file"]} {info["version"]} 25' in lines, lines[-5:])
    check("drained " + EMPTY in lines, "native drain")
    counts = re.findall(r"^closed \d+ prepared (\d+) finalized (\d+) live (\d+)$", "\n".join(lines), re.M)
    check(counts == [(str(obs["prepared"]), str(obs["finalized"]), "0")], counts)
    rows = []
    for row in obs["rows"]:
        payload = row["payload"]
        data = "null" if payload["kind"] == "null" else {
            "blob": {"value": base64.b64encode(bytes.fromhex(payload["value"])).decode("ascii")}}
        rows.append([{"integer": {"value": row["id"]}}, {"string": {"value": row["label"]["value"]}}, data])
    states = [dict(autocommit=s["autocommit"], count=s["visible"]) for s in obs["transactions"]]
    unique = obs["unique"]
    duplicate = {k: unique[k] for k in ("autocommit", "extended", "primary", "rc", "stage")}
    finalized = dict(duplicate, stage="finalize", rc=unique["finalize"])
    busy = [dict(stage="close", autocommit=True, rc=s["rc"], primary=s["primary"], extended=s["extended"])
            for s in obs["close"] if s["rc"]]
    expected = dict(rows=rows, states=states, duplicate=duplicate, finalized=finalized, busy=busy, total=len(rows))
    results = [json.loads(s) for s in lines if s.startswith('{"ok":')]
    check(results == [{"ok": expected}], results)
    return dict(version=info["version"], symbols=25, rows=len(rows), states=len(states), counts=counts,
                errors=[duplicate["extended"], finalized["extended"], *[s["rc"] for s in busy]])


def directory():
    report = json.loads(run(ABI / "observer.py")[-1])
    lines = report.pop("lines")
    for line in ['zero {"ok":"timeout"}', 'invalid {"err":-1}', 'loss 17 {"ok":"rescan"}',
                 'loss 18 {"ok":"rescan"}', "drain true", 'revoked Err("the call was cancelled")', EMPTY]:
        check(lines.count(line) == 1, lines)
    changes = []
    for i in range(3):
        prefix = f"op {i} "
        batch, = [json.loads(s[len(prefix):])["ok"]["changes"]["items"] for s in lines if s.startswith(prefix)]
        items = []
        for event in batch:
            name = event["name"][SYSTEM]
            raw = bytes(name["units"]) if SYSTEM == "windows" else base64.b64decode(name["data"], validate=True)
            items.append((event["kind"], raw.decode("ascii"), event["native"]))
        changes.append(items)
        if i == 1:
            cookies = [e["cookie"] for e in batch]
            check(cookies == [None, None] if SYSTEM == "windows" else
                  len(cookies) == 2 and cookies[0] and cookies[0] == cookies[1], cookies)
    add, old, new, remove = (1, 4, 5, 2) if SYSTEM == "windows" else (256, 64, 128, 512)
    check(changes[0][0] == ("added", "alpha", add) and
          all(x == ("changed", "alpha", 3 if SYSTEM == "windows" else 2) for x in changes[0][1:]), changes)
    check(changes[1] == [("moved_from", "alpha", old), ("moved_to", "beta", new)], changes)
    check(changes[2] == [("removed", "beta", remove)], changes)
    return dict(**report, changes=changes, rescan=["loss", "truncated"], drained=True)


if __name__ == "__main__":
    print(json.dumps(dict(callbacks=callbacks(), sqlite=database(), watch=directory()), indent=2))
