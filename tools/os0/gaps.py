"""L03: union of checked references plus direct public items from six modules."""
import json
from pathlib import Path
import re
import subprocess
import sys

from methods import HERE, WIN, LINUX, sha
from paths import definition, load, verify
from net_api import items

MODULES = {"path": "C02", "io": "C03", "fs": "C05", "process": "C08",
           "net": "C13", "ffi": "C29"}
RECEIVERS = {
    "BufReader": "::<std::io::Cursor<Vec<u8>>>", "BufWriter": "::<Vec<u8>>", "LineWriter": "::<Vec<u8>>",
    "Take": "::<&[u8]>", "Chain": "::<&[u8], &[u8]>", "Bytes": "::<&[u8]>",
    "IntoInnerError": "::<Vec<u8>>", "Lines": "::<&[u8]>", "Split": "::<&[u8]>",
    "IsTerminal": "std::io::Stdout", "Termination": "()",
}
ARGS = {"CString::new": "Vec<u8>", "DirBuilder::create": "&str", "VaList::next_arg": "i32"}


def label(key):
    module, name = key.removeprefix("std::").split("::", 1)
    if module == "os":
        module, name = name.split("::", 2)[1:]
    if module == "ffi" and name.startswith(("Os", "CStr", "FromBytes", "FromVec", "NulError", "IntoString")):
        return "C02"
    return MODULES.get(module, "extra")


def owner(path):
    module, file = path.rsplit("/", 1)
    return "std::" + module.replace("/", "::") + "::" + file.split(".")[1]


def main(archive):
    compiler = subprocess.check_output(["rustc", "-Vv"], text=True)
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    root /= "share/doc/rust/html/std"
    rows, inputs, hashes, extra = {}, {}, {}, {}

    def add(key, path, kind, state, targets, source, ref=None):
        if key in rows:
            raise ValueError(key)
        rows[key] = [label(key), source, path, kind, state.get("since"), state.get("deprecated"),
                     state.get("stability", state.get("status")), targets]
        if ref:
            extra[key] = dict(stability="stable", checked=targets, reference=ref)

    for name in ("methods", "paths", "error-api", "net-api"):
        raw = (HERE / (name + ".json")).read_bytes()
        inputs[name] = sha(raw.replace(b"\r\n", b"\n"))
        data = json.loads(raw)
        if (data["version"] != "1.100.1" or "commit-hash: " + data["compiler"] not in compiler
                or "host: " + LINUX not in compiler):
            raise ValueError(name)
        for page, digest in data.get("html_sha256", {}).items():
            if sha((root / page).read_bytes()) != digest:
                raise ValueError(page)
            hashes[page] = digest
        if name == "methods":
            for page, p in data["pages"].items():
                if sha((root / page).read_bytes()) != p["sha256"]:
                    raise ValueError(page)
                hashes[page] = p["sha256"]
                for method, meta in p["methods"].items():
                    targets = p["stable_checked_on"] if meta["status"] == "stable" else []
                    add(owner(page)+"::"+method, page, meta["kind"], meta, targets, name)
        else:
            for key, meta in data["entries"].items():
                add(key, meta["page"], meta["kind"], meta, meta["checked"], name)

    aliases = {}
    for module in MODULES:
        for file in sorted((root / module).glob("*.html")):
            kind, _, name = file.stem.partition(".")
            if kind not in {"struct", "enum", "trait", "type", "constant", "fn"}:
                continue
            page = module + "/" + file.name
            key = owner(page)
            if key in rows:
                continue
            body = load(root, page, hashes)
            _, state = definition(body)
            stable = state["stability"] == "stable"
            ref = "{ #[allow(unused_imports)] use " + key + " as _; }" if stable else None
            if stable and module == "ffi" and name.startswith("c_"):
                # Check both public reexports and type identity, count just once.
                aliases[key] = ["core::ffi::"+name, "std::os::raw::"+name]
                ref = "{ " + " ".join("let _: *const " + src +
                    " = std::ptr::null::<" + key + ">();" for src in aliases[key]) + " }"
            add(key, page, kind, state, [], "L03", ref)
            if not stable or kind not in ("struct", "enum", "trait"):
                continue
            direct = re.split(r'<h2 id="(?:trait-implementations|implementors|'
                              r'synthetic-implementations|dyn-compatibility|deref-methods)', body)[0]
            for method, role, _, meta in items(direct, kind == "trait"):
                if key+"::"+method in rows:
                    continue
                impl = RECEIVERS.get(name, "")
                receiver = f"<{impl} as {key}>" if kind == "trait" else key + impl
                param = ARGS.get(name+"::"+method)
                ref = receiver + "::" + method + ("::<"+param+">" if param else "")
                if role == "variant":
                    ref = "{ #[allow(unused_imports)] use " + ref + " as _; }"
                add(key+"::"+method, page, role, meta, [], "L03",
                    ref if meta["stability"] == "stable" else None)
    verify({"entries": extra}, archive)
    evidence = {}
    for stem in ("lexical", "files", "process", "errors", "loopback"):
        for system in ("windows", "linux"):
            file = HERE / f"{stem}-{system}.json"
            evidence[file.name] = sha(file.read_bytes().replace(b"\r\n", b"\n"))
    for name in ("reference.h", "windows.json", "linux.json"):
        file = HERE.parent / "abi" / name
        evidence["../abi/" + name] = sha(file.read_bytes().replace(b"\r\n", b"\n"))
    groups = {"both": [], "windows": [], "linux": [], "unverified": []}
    for key, row in sorted(rows.items()):
        targets = set(row.pop())
        group = {frozenset((WIN, LINUX)): "both", frozenset((WIN,)): "windows",
                 frozenset((LINUX,)): "linux", frozenset(): "unverified"}[frozenset(targets)]
        groups[group].append(key)
        row.append(group)
    report = dict(version=data["version"], compiler=data["compiler"], targets=[WIN, LINUX],
                  behavior_files=evidence,
                  inputs=inputs, pages=hashes, aliases=aliases, windows_std_sha256=data["windows_std_sha256"],
                  counts={k:len(v) for k,v in groups.items()},
                  columns="name capability source page kind since deprecated state compiled".split())
    print(json.dumps(report, indent=2, sort_keys=True)[:-2] + ',\n  "rows": [')
    print(",\n".join("    "+json.dumps([k]+rows[k]) for k in sorted(rows)))
    print("  ]\n}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
