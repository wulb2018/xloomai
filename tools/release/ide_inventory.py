"""L45: scan tracked release inputs. Never open user settings or built applications."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[2]
PATTERNS = {
    "embedded": r"include_(?:bytes|str)!",
    "tool_lookup": r"current_exe\(|Command::new\(|\bcommand\(|CARGO_MANIFEST_DIR",
    "environment": r"\benv::var(?:_os)?\(|USERPROFILE|LOCALAPPDATA|APPDATA|XDG_|SystemRoot",
    "native_load": r"LoadLibrary|GetProcAddress|extern [^ ]*system|WebView2",
    "fixed_path_candidate": r"(?i)\b[a-z]:[\\/]|/(?:usr|home|opt|mnt|root)/",
    "build_tools": r"\b(?:cargo|rustc|cygpath|node|wsl\.exe|java\.exe|pkg-config)\b",
}
INPUTS = ["ide/src", "ide/build.rs", "ide/Cargo.toml", "ide/Cargo.lock", "ide/dist.sh",
          "ide/x", "ide/assets", "ide/desktop", "tools/release/pack.sh", "tools/release/linux.sh",
          "tools/release/licenses.sh", "tools/release/docs.js"]
files = subprocess.check_output(["git", "ls-files", "-z", "--", *INPUTS], cwd=ROOT).decode().split("\0")
hits, kinds = {}, Counter()
digest = hashlib.sha256()
for name in sorted(filter(None, files)):
    path = ROOT / name
    if path.is_symlink():
        raise ValueError(name)
    data = path.read_bytes().replace(b"\r\n", b"\n")
    digest.update(name.encode() + b"\0" + hashlib.sha256(data).digest())
    kinds[path.suffix] += 1
    if path.suffix not in (".rs", ".x", ".sh", ".js", ".html", ".toml"):
        continue
    lines = data.decode().splitlines()
    for label, pattern in PATTERNS.items():
        matches = [i for i, line in enumerate(lines, 1)
                   if not line.lstrip().startswith(("//", "# ")) and re.search(pattern, line)]
        if matches:
            hits.setdefault(label, {})[name] = matches

manifest = tomllib.loads((ROOT / "ide/Cargo.toml").read_text(encoding="utf8"))
lock = tomllib.loads((ROOT / "ide/Cargo.lock").read_text(encoding="utf8"))
versions = {}
for package in lock["package"]:
    versions.setdefault(package["name"], []).append(package["version"])
groups = {"common": manifest["dependencies"]}
for platform, section in manifest["target"].items():
    groups[platform] = section.get("dependencies", {})
deps = {}
for platform, packages in groups.items():
    deps[platform] = {name: {"locked": versions[name],
                             "path": spec.get("path") if isinstance(spec, dict) else None}
                      for name, spec in packages.items()}

dist = (ROOT / "ide/dist.sh").read_text(encoding="utf8")
pack = (ROOT / "tools/release/pack.sh").read_text(encoding="utf8")
def installed(script):
    names = re.search(r"for (?:p|name) in ([\w ]+); do", script)
    if not names:
        raise ValueError("review installer loop")
    return set(names[1].split())

cli = installed(pack)
ide = installed(dist) | set(re.findall(r'put "ide/.*/([\w-]+)\.exe"', dist))
if manifest["package"]["default-run"] not in ide:
    raise ValueError("IDE entry point missing")
print(json.dumps(dict(inputs_sha256=digest.hexdigest(), files=kinds, candidates=hits,
                      dependencies=deps, cli=sorted(cli), ide=sorted(ide),
                      ide_only=sorted(ide-cli), cli_only=sorted(cli-ide)), indent=2, sort_keys=True))
