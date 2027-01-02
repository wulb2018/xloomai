"""Build and independently recompute the local release inventory."""
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess
import sys
import tarfile
import tomllib
import zipfile

CLI = {"x", "xhost", "xtest"}
DESKTOP = CLI | {"xstudio", "x-document", "x-capture", "x-dictate"}
IMAGES = {
    f"{prefix}{package}.{unit}.{ext}"
    for prefix in ("", "en/")
    for package, units in {
        "xide": "Studio StudioBuild Settings TimerView Listing Documents Pdf Program",
        "controller": "Dictate Configuration Editor",
        "recovery": "Permissions Archive",
    }.items()
    for unit in units.split()
    for ext in ("xs", "tools.json")
}
TARGETS = {"windows": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def program(data, windows):
    require(not re.search(rb"(?i)[a-z]:[\\/]+Users[\\/]|/root/\.cargo|/home/\w+/|AI_Projects|/\.cache/xloom-release/", data),
            "local build path in program")
    if not windows:
        require(data.startswith(b"\x7fELF\x02\x01") and data[18:20] == b"\x3e\x00", "expected x64 ELF")
        return
    pe = struct.unpack_from("<I", data, 60)[0]
    require(data[:2] == b"MZ" and data[pe:pe+6] == b"PE\0\0\x64\x86", "expected x64 PE")
    count, size, magic = struct.unpack_from("<H12xH2xH", data, pe+6)
    require(magic == 0x20b and size >= 128, "expected PE32+")
    sections = pe + 24 + size

    def offset(rva):
        for i in range(count):
            base, length, start = struct.unpack_from("<III", data, sections + i*40 + 12)
            if base <= rva < base + length:
                return start + rva - base
        raise ValueError("invalid PE address")

    imports = struct.unpack_from("<I", data, pe + 24 + 120)[0]
    if imports == 0:  # X images have no direct imports.
        return
    pos = offset(imports)
    while True:
        name = struct.unpack_from("<I", data, pos + 12)[0]
        if not name:
            break
        start = offset(name)
        dll = data[start:data.index(b"\0", start)].lower()
        require(not dll.startswith((b"vcruntime140", b"msvcp140", b"api-ms-win-crt")), f"dynamic CRT {dll}")
        pos += 20


def inspect(path, root, names, license_text, windows, ide):
    files, programs, payload = set(), {}, {}
    with (zipfile.ZipFile(path) if windows else tarfile.open(path, "r:gz")) as archive:
        for item in archive.infolist() if windows else archive:
            full = item.filename if windows else item.name
            if windows:
                require((item.external_attr >> 16) & 0o170000 != 0o120000, full)
            else:
                require(item.isdir() or item.isfile(), full)
            parts = full.rstrip("/").split("/")
            require(parts[0] == root and not any(x in ("", ".", "..") or "\\" in x or ":" in x for x in parts), full)
            directory = item.is_dir() if windows else item.isdir()
            if directory:
                continue
            name = "/".join(parts[1:])
            require(name and name not in files, full)
            files.add(name)
            if ide:
                require(name in names | IMAGES | {"App.cmd", "README.md", "LICENSE"} or
                        re.fullmatch(r"(?:guide/(?:references/)?[^/]+\.md|licenses/(?:README.md|texts.txt|rust-std.html))", name), full)
            data = archive.read(item) if windows else archive.extractfile(item).read()
            if ide and name.endswith((".xs", ".cmd", ".tools.json")):
                payload[name] = sha(data)
            if name == "LICENSE":
                require(data == license_text, full)
            if name in names:
                require(windows or item.mode & 0o111, full)
                program(data, windows)
                programs[name] = sha(data)
            elif ide and name.endswith(".xs"):
                program(data, True)
            else:
                require(not name.lower().endswith((".exe", ".dll")) and not data.startswith((b"MZ", b"\x7fELF")), full)
    require(programs.keys() == names and len(set(programs.values())) == len(names), root)
    require({"LICENSE", "README.md", "licenses/README.md", "licenses/texts.txt"} <= files, root)
    require(("App.cmd" if ide else "editors/x-lang.vsix") in files, root)
    if ide:
        require(IMAGES <= files, sorted(IMAGES - files))
    return dict(size=path.stat().st_size, sha256=sha(path.read_bytes()), programs=programs, payload=payload, files=sorted(files))


def inventory(folder, commit, rust):
    require(re.fullmatch("[0-9a-f]{40}", commit), "commit")
    def read(path):
        return subprocess.check_output(["git", "show", f"{commit}:{path}"])

    license_text = read("LICENSE")
    require(license_text.strip(), "empty LICENSE")
    version = tomllib.loads(read("Cargo.toml").decode())["workspace"]["package"]["version"]
    require(re.fullmatch(r"\d+\.\d+\.\d+[-.a-zA-Z0-9]*", version), version)
    locks = {p: sha(read(p)) for p in ("Cargo.lock", "ide/desktop/Cargo.lock")}
    packages = {}
    for prefix, platform, names in (("x", "windows", CLI), ("x", "linux", CLI), ("x-ide", "windows", DESKTOP)):
        win = platform == "windows"
        root = f"{prefix}-{version}-{platform}-x64"
        path = folder / (root + (".zip" if win else ".tar.gz"))
        packages[path.name] = inspect(path, root, {p + (".exe" if win else "") for p in names},
                                      license_text, win, prefix == "x-ide")
    cli, linux, ide = packages.values()
    require(cli["programs"].items() <= ide["programs"].items(), "IDE toolchain differs")
    plugin = "editors/xlang-intellij.zip"
    require((plugin in cli["files"]) == (plugin in linux["files"]), "IntelliJ mismatch")
    require(rust.keys() == TARGETS.keys() and all(v.startswith("rustc ") for v in rust.values()), "rustc")
    return dict(version=version, commit=commit, packages=packages, locks=locks,
                targets=TARGETS, rustc=rust, intellij=plugin in cli["files"])


def main(mode, directory, *args):
    folder = Path(directory)
    manifest = folder / "release.json"
    sums = folder / "SHA256SUMS"
    if mode == "create":
        rust = {os: (folder.parent / (os + ".rustc")).read_text().strip() for os in TARGETS}
        result = inventory(folder, args[0], rust)
        manifest.write_text(json.dumps(result, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
                            encoding="utf8", newline="\n")
    else:
        actual = json.loads(manifest.read_bytes())
        result = inventory(folder, actual["commit"], actual["rustc"])
        require(actual == result, "release.json differs")
    checks = "".join(f"{item['sha256']}  {name}\n" for name, item in result["packages"].items())
    checks += f"{sha(manifest.read_bytes())}  release.json\n"
    if mode == "create":
        sums.write_bytes(checks.encode())
    else:
        require(sums.read_bytes() == checks.encode(), "SHA256SUMS differs")
        require({p.name for p in folder.iterdir()} == set(result["packages"]) | {"release.json", "SHA256SUMS"},
                "unexpected batch contents")


if __name__ == "__main__":
    main(*sys.argv[1:])
