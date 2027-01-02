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
          "ide/x", "ide/controller", "ide/recovery", "ide/assets", "ide/desktop",
          "ide/text", "tools/ide_text.py",
          "tools/release/pack.sh", "tools/release/linux.sh",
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
    if path.suffix not in (".rs", ".x", ".sh", ".js", ".html", ".toml", ".cmd", ".ps1"):
        continue
    lines = data.decode().splitlines()
    for label, pattern in PATTERNS.items():
        matches = [i for i, line in enumerate(lines, 1)
                   if not line.lstrip().startswith(("//", "# ")) and re.search(pattern, line)]
        if matches:
            hits.setdefault(label, {})[name] = matches

def workspace(folder):
    manifest = tomllib.loads((folder / "Cargo.toml").read_text(encoding="utf8"))
    lock = tomllib.loads((folder / "Cargo.lock").read_text(encoding="utf8"))
    package = manifest["package"]
    root, = (p for p in lock["package"] if p["name"] == package["name"]
             and p["version"] == package["version"] and "source" not in p)
    direct = {item.split()[0] for item in root["dependencies"]}
    versions = {}
    for item in lock["package"]:
        versions.setdefault(item["name"], []).append(item["version"])
    groups = {"common": manifest["dependencies"]}
    for platform, section in manifest.get("target", {}).items():
        groups[platform] = section.get("dependencies", {})
    deps = {}
    for platform, packages in groups.items():
        deps[platform] = {}
        for name, spec in packages.items():
            options = spec if isinstance(spec, dict) else {}
            actual = options.get("package", name)
            if actual not in direct:
                raise ValueError(f"{folder.name}: missing direct dependency {actual}")
            deps[platform][name] = dict(locked=versions[actual], path=options.get("path"))
    return package.get("default-run", package["name"]), deps


entry, deps = workspace(ROOT / "ide")
desktop_entry, desktop_deps = workspace(ROOT / "ide/desktop")
cmd = (ROOT / "ide/desktop/pack.cmd").read_text(encoding="utf8")
desktop_bins = set(re.findall(r"\b([\w-]+)\.exe\b", cmd, flags=re.I))
if desktop_entry not in desktop_bins:
    raise ValueError("desktop entry point missing")
units = {}
for name in files:
    if name.endswith("/x.pack"):
        folder = str(Path(name).parent.as_posix())
        units[folder] = dict(sources=sum(p.startswith(folder + "/") and p.endswith(".x")
                                        for p in files),
                             tracked_lock=folder + "/x.lock" in files)

dist = (ROOT / "ide/dist.sh").read_text(encoding="utf8")
pack = (ROOT / "tools/release/pack.sh").read_text(encoding="utf8")
def installed(script):
    names = re.search(r"for (?:p|name) in ([\w ]+); do", script)
    if not names:
        raise ValueError("review installer loop")
    return set(names[1].split())

cli = installed(pack)
ide = installed(dist) | set(re.findall(r'put "ide/.*/([\w-]+)\.exe"', dist))
if entry not in ide:
    raise ValueError("IDE entry point missing")
print(json.dumps(dict(inputs_sha256=digest.hexdigest(), files=kinds, candidates=hits,
                      desktop=dict(entry=desktop_entry, dependencies=desktop_deps,
                                   executables=sorted(desktop_bins)), x_packages=units,
                      dependencies=deps, cli=sorted(cli), ide=sorted(ide),
                      ide_only=sorted(ide-cli), cli_only=sorted(cli-ide)), indent=2, sort_keys=True))
