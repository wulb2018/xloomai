"""核对 Linux 编译结果，把程序、许可和准备好的文档拼成可重复的安装包。"""
import argparse
import gzip
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile

PROGRAMS = {"x", "xhost", "xtest"}
LICENSES = {"licenses/README.md", "licenses/texts.txt", "licenses/rust-std.html"}
FILES = PROGRAMS | LICENSES | {"commit", "rustc", "needs.json"}
LIBRARIES = {"ld-linux-x86-64.so.2", "libc.so.6", "libm.so.6", "libdl.so.2",
             "libpthread.so.0", "librt.so.1", "libgcc_s.so.1"}


def check(path, commit):
    files = {}
    with tarfile.open(path, "r:") as tar:
        for m in tar:
            if m.name not in FILES or not m.isfile() or m.name in files:
                raise ValueError(f"unexpected member: {m.name}")
            files[m.name] = tar.extractfile(m).read()
    if FILES - files.keys():
        raise ValueError(f"missing files: {sorted(FILES - files.keys())}")
    if not re.fullmatch("[0-9a-f]{40}", commit) or files["commit"] != (commit + "\n").encode():
        raise ValueError("commit mismatch")
    for name in PROGRAMS:
        data = files[name]
        if not data.startswith(b"\x7fELF\x02\x01") or data[18:20] != b"\x3e\x00":
            raise ValueError(f"{name}: expected x86-64 ELF")
    needs = json.loads(files["needs.json"].decode("utf-8"))
    if not isinstance(needs, dict):
        raise ValueError("invalid needs.json")
    version = needs.get("glibc")
    if (not isinstance(version, str) or not re.fullmatch(r"[0-9]+(?:\.[0-9]+)+", version)
            or tuple(map(int, version.split("."))) > (2, 28)):
        raise ValueError(f"invalid or unsupported glibc version: {version}")
    libs = needs.get("libraries")
    if not isinstance(libs, list) or not libs or not all(isinstance(s, str) and s in LIBRARIES for s in libs):
        raise ValueError(f"invalid or unsupported libraries: {libs}")
    return files


def pack(files, commit, root, output):
    # 先收集名字，拒绝准备目录中的链接和与编译结果同名的文件。
    entries = {"": None, "licenses": None}
    for name in PROGRAMS | LICENSES:
        entries[name] = files[name]
    for path in root.rglob("*"):
        name = path.relative_to(root).as_posix()
        if path.is_symlink() or name in entries or not (path.is_dir() or path.is_file()):
            raise ValueError(f"unexpected package entry: {name}")
        entries[name] = None if path.is_dir() else path
    if "glibc 2.28 " not in (root / "README.md").read_text(encoding="utf-8"):
        raise ValueError("README.md must specify glibc 2.28")
    timestamp = int(subprocess.check_output(["git", "show", "-s", "--format=%ct", commit]))
    with output.open("wb") as raw, gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz, \
            tarfile.open(fileobj=gz, mode="w") as tar:
        for name, source in sorted(entries.items()):
            # 从空白头开始，不带本机的属主、权限和时间。
            info = tarfile.TarInfo(root.name + ("/" + name if name else ""))
            info.mtime = timestamp
            if source is None:
                info.type = tarfile.DIRTYPE
                info.mode = 0o755
                tar.addfile(info)
            else:
                data = source.read_bytes() if isinstance(source, Path) else source
                info.mode = 0o755 if name in PROGRAMS else 0o644
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
    (root.parent / "linux.rustc").write_bytes(files["rustc"])


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("check", "pack"):
        sub = commands.add_parser(command)
        sub.add_argument("archive", type=Path)
        sub.add_argument("commit")
        if command == "pack":
            sub.add_argument("root", type=Path)
            sub.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        files = check(args.archive, args.commit)
        if args.command == "pack":
            pack(files, args.commit, args.root.resolve(), args.output)
    except (ValueError, OSError, tarfile.TarError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
