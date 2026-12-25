"""L04: additive system-module reference inventory from the local pinned rustdoc."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

from methods import HERE, LINUX, WIN, STD_HASH, sha
from paths import definition, load
from net_api import items

ROOTS = ("env", "os/windows", "os/unix", "os/linux", "os/raw", "os/fd", "time", "thread",
         "sync", "future", "task", "panic", "backtrace", "error", "alloc", "mem", "ptr", "pin")


def compile_refs(target, tmp, entries):
    source = tmp / "extra.rs"
    args = ["rustc", "--edition=2021", "--crate-type=lib", "--emit=metadata",
            "--target", target, "--out-dir", str(tmp), "--error-format=json"]
    if target == WIN:
        args.extend(["--sysroot", str(tmp)])
    # One import per line. Only reject diagnosed rows, then demand a clean
    # independent compilation of all survivors. Never infer from host cfg.
    names = list(entries)
    while names:
        source.write_text("".join(f"#[allow(deprecated, unused_imports)] use {k} as _;\n" for k in names))
        run = subprocess.run([*args, str(source)], capture_output=True, text=True, timeout=60)
        if not run.returncode:
            for key in names:
                entries[key][-1].append("ok")
            return len(names)
        failures = {}
        for line in run.stderr.splitlines():
            msg = json.loads(line)
            if msg["level"] != "error" or not msg.get("code"):
                continue
            code = msg["code"]["code"]
            if code not in ("E0432", "E0433", "E0603", "E0658"):
                raise RuntimeError(msg["message"])
            for span in msg["spans"]:
                if span["is_primary"] and Path(span["file_name"]) == source:
                    failures[names[span["line_start"]-1]] = code
        if not failures:
            raise RuntimeError(run.stderr[:512])
        for key, code in failures.items():
            entries[key][-1].append(code)
        names = [k for k in names if k not in failures]
    raise ValueError("no accepted references")


def main(archive):
    base = json.loads((HERE / "gaps.json").read_bytes())
    compiler = subprocess.check_output(["rustc", "-Vv"], text=True)
    if base["compiler"] not in compiler or sha(archive.read_bytes()) != STD_HASH:
        raise ValueError("wrong toolchain")
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    root /= "share/doc/rust/html/std"
    existing = {row[0] for row in base["rows"]}
    pages, names, members, redirects = {}, {}, {}, {}
    for module in ROOTS:
        for file in sorted((root / module).rglob("*.html")):
            kind, _, name = file.stem.partition(".")
            if kind not in {"fn", "type", "constant", "struct", "enum", "union", "trait", "static"}:
                continue
            page = file.relative_to(root).as_posix()
            key = "std::" + "::".join((*file.parent.relative_to(root).parts, name))
            with file.open("rb") as stream:
                link = re.search(rb'http-equiv="refresh" content="0;URL=([^"]+)"', stream.read(512))
            if link:
                redirects[page] = link[1].decode()
                continue
            body = load(root, page, pages)
            if '<pre class="rust item-decl">' not in body:
                raise ValueError(page)
            _, state = definition(body)
            if state["stability"] != "stable":
                continue
            if key not in existing:
                names[key] = [page, kind, state["since"], state["deprecated"], []]
            if kind not in ("trait", "enum", "struct"):
                continue
            direct = re.split(r'<h2 id="(?:trait-implementations|implementors|'
                              r'synthetic-implementations|dyn-compatibility|deref-methods)', body)[0]
            for part, role, _, meta in items(direct, kind == "trait"):
                member = key + "::" + part
                if member in existing or meta["stability"] != "stable":
                    continue
                if role == "variant":
                    names[member] = [page, role, meta["since"], meta["deprecated"], []]
                else:
                    members[member] = [page, role, meta["since"], meta["deprecated"]]
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        lib = f"lib/rustlib/{WIN}/lib"
        prefix = f"rust-std-1.100.1-{WIN}/rust-std-{WIN}/{lib}/"
        dest = tmp / lib
        dest.mkdir(parents=True)
        with tarfile.open(archive) as tf:
            for entry in tf:
                if entry.isfile() and entry.name.startswith(prefix) and entry.name.endswith((".rlib", ".rmeta")):
                    (dest / Path(entry.name).name).write_bytes(tf.extractfile(entry).read())
        counts = [compile_refs(t, tmp, names) for t in (WIN, LINUX)]
    print(json.dumps(dict(version=base["version"], compiler=base["compiler"], modules=ROOTS,
                          targets=[WIN, LINUX], import_counts=counts, pages=pages,
                          redirects=redirects), indent=2)[:-2] + ",")
    for section, data, suffix in [("imports", names, ","), ("documentation_only", members, "")]:
        print(f'  "{section}": [')
        print(",\n".join("    "+json.dumps([k]+data[k]) for k in sorted(data)))
        print("  ]"+suffix)
    print("}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
