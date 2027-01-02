"""Compare the packaged Markdown code with the batch's Git commit before launch."""
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import zipfile

INLINE = re.compile(r"(?<!\x60)(\x60+)(?!\x60).*?(?<!\x60)\1(?!\x60)")
ROOTS = ("docs/manual/", "skills/x-lang/", "spec/", "docs/errors/")


def code(data):
    lines = data.decode("utf8").split("\n")
    fence = ""
    result = {}
    for number, line in enumerate(lines, 1):
        if fence:
            result[number] = line
            mark = line.strip()
            if mark.startswith(fence) and not mark.strip(fence[0]):
                fence = ""
        elif start := re.match(r"\s*(\x60{3,}|~{3,})", line):
            fence = start[1]
            result[number] = line
        elif spans := [m[0] for m in INLINE.finditer(line)]:
            result[number] = spans
    return len(lines), result


def documents(path):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            for name in archive.namelist():
                if name.endswith(".md"):
                    yield name.partition("/")[2], archive.read(name)
    else:
        with tarfile.open(path, "r:gz") as archive:
            for item in archive:
                if item.isfile() and item.name.endswith(".md"):
                    yield item.name.partition("/")[2], archive.extractfile(item).read()


def check(folder):
    batch = json.loads((folder / "release.json").read_bytes())
    commit = batch["commit"]
    if not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("invalid commit")
    raw = subprocess.check_output(["git", "-c", "core.autocrlf=false", "archive",
                                   commit, *ROOTS])
    with tarfile.open(fileobj=io.BytesIO(raw)) as src:
        original = {f.name: code(src.extractfile(f).read()) for f in src
                    if f.isfile() and f.name.endswith(".md")}
    failed = False
    for package in batch["packages"]:
        expected = original.copy()
        roots = ROOTS
        if package.startswith("x-ide-"):
            roots = ("guide/",)
            expected = {"guide/" + p.removeprefix(ROOTS[1]): v
                        for p, v in original.items() if p.startswith(ROOTS[1])}
        actual = {p: code(data) for p, data in documents(folder / package)
                  if p.startswith(roots)}
        if not expected or actual.keys() != expected.keys():
            print(package, "document set differs", sorted(actual.keys() ^ expected.keys()))
            failed = True
        changed = 0
        for path in sorted(expected.keys() & actual.keys()):
            count, before = expected[path]
            size, after = actual[path]
            if count != size:
                print(package, path, "line count differs")
                failed = True
            for n in sorted(before.keys() | after.keys()):
                if before.get(n) != after.get(n):
                    print(f"{package} {path}:{n} code differs")
                    changed += 1
        print(f"{package}: {len(actual)} documents, {changed} changed code lines")
        failed |= changed != 0
    return failed


if __name__ == "__main__":
    sys.exit(check(Path(sys.argv[1])))
