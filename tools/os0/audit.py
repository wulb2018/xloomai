"""L39: check pinned evidence links and report additive target differences."""
import json
from pathlib import Path
from hashlib import sha256
import sys

BASE = Path(__file__).resolve().parent


def digest(file):
    return sha256(file.read_bytes().replace(b"\r\n", b"\n")).hexdigest()


def compare(old, new):
    def keyed(data):
        by_name = {row[0]: row for row in data["rows"]}
        if len(by_name) != len(data["rows"]):
            raise ValueError("duplicate public path")
        return by_name
    before, after = keyed(old), keyed(new)
    return {"added": sorted(after.keys()-before.keys()), "removed": sorted(before.keys()-after.keys()),
            "changed": sorted(k for k in before.keys() & after.keys() if before[k] != after[k])}


def main(previous):
    baseline = json.loads((BASE / "gaps.json").read_bytes())
    extensions = json.loads((BASE / "extensions.json").read_bytes())
    for field in ("compiler", "version", "targets"):
        if baseline[field] != extensions[field]:
            raise ValueError(field)
    previous = json.loads(previous.read_bytes()) if previous else baseline
    stale = []
    for name, expected in baseline["inputs"].items():
        if digest(BASE / (name + ".json")) != expected:
            stale.append(name)
    for name, expected in baseline["behavior_files"].items():
        if digest(BASE / name) != expected:
            stale.append(name)
    groups = {"windows": set(), "linux": set()}
    for name, *_, status in baseline["rows"]:
        if status not in ("windows", "linux", "both", "unverified"):
            raise ValueError(status)
        for os_name, rows in groups.items():
            if status in ("both", os_name):
                rows.add(name)
    prior = {r[0] for r in baseline["rows"]}
    for name, *_, targets in extensions["imports"]:
        if name in prior or len(targets) != 2:
            raise ValueError(name)
        prior.add(name)
        for rows, result in zip(groups.values(), targets):
            if result == "ok":
                rows.add(name)
    members = json.loads((BASE / "members.json").read_bytes())
    if members["source"] != digest(BASE / "extensions.json") or members["targets"] != baseline["targets"]:
        raise ValueError("member metadata")
    expected = {row[0] for row in extensions["documentation_only"]}
    for name, _, mask in members["members"]:
        if mask not in ("11", "01", "10") or name in prior:
            raise ValueError(name)
        expected.remove(name)
        for rows, bit in zip(groups.values(), mask):
            if bit == "1":
                rows.add(name)
    if expected:
        raise ValueError("members missing")
    win, linux = groups.values()
    evidence = {}
    for pattern in ("lexical", "files", "process", "errors", "loopback", "stream", "objects",
                    "../abi/sqlite/{}", "../abi/embedded/{}", "../os1/stress-{}", "../os1/reader-{}"):
        pair = {}
        for system in groups:
            stem = pattern.format(system) if "{}" in pattern else pattern+"-"+system
            file = BASE / (stem+".json")
            data = json.loads(file.read_bytes())
            pair[system] = dict(digest=digest(file), version=data.get("rustc") or data.get("python") or data.get("version"),
                                sections=sorted(data))
            if pattern == "../os1/reader-{}":
                pair[system]["ns"] = data["ns"]
                pair[system]["cases"] = data["cases"]
        if "cases" in pair["windows"] and pair["windows"]["cases"] != pair["linux"]["cases"]:
            stale.append(pattern)
        evidence[pattern] = pair
    print(json.dumps(dict(version=baseline["version"], stale=stale,
                          delta=compare(previous, baseline), common=len(win & linux),
                          windows_only=sorted(win-linux), linux_only=sorted(linux-win),
                          evidence=evidence), indent=2))
    if stale:
        sys.exit(1)


if __name__ == "__main__":
    main(Path(sys.argv[1]) if len(sys.argv) == 2 else None)
