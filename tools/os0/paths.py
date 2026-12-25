"""OS0 132: inventory local rustdoc and compile qualified references without linking."""
import html
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib

from methods import HERE, LINUX, STD_HASH, WIN, compile_names, sha


def plain(fragment):
    return " ".join(html.unescape(re.sub(r"<[^>]*>", "", fragment)).replace("ⓘ", "").split())


def load(root, path, hashes):
    raw = (root / path).read_bytes()
    hashes[path] = sha(raw)
    text = raw.decode()
    if 'data-rustdoc-version="1.100.1 ' not in text:
        raise ValueError("unexpected rustdoc version: " + path)
    return text.split("<main>", 1)[1]


def status(header, info):
    since = re.search(r'Stable since Rust version ([\d.]+)', header)
    dep = re.search(r'Deprecated since ([\d.]+)', info)
    return {
        "stability": "unstable" if "stab unstable" in info else "stable" if since else "unknown",
        "since": since[1] if since else None,
        "deprecated": dep[1] if dep else ("unknown" if "stab deprecated" in info else None),
    }


def definition(body):
    heading, rest = body.split('<pre class="rust item-decl">', 1)
    declaration, tail = rest.split("</pre>", 1)
    info = re.split(r"<details|<h2 |<div class=\"docblock\"", tail, maxsplit=1)[0]
    return plain(declaration), status(heading, info)


def methods(body, trait):
    # Stop before deref, trait impls, default blanket impls and implementors.
    body = re.split(r'<h2 id="(?:deref-methods|trait-implementations|synthetic-implementations|'
                    r'blanket-implementations|dyn-compatibility|implementors)', body, maxsplit=1)[0]
    sections = re.split(r'<section id="((?:ty)?method)\.(\w+)" class="method">', body)
    for kind, name, rest in zip(sections[1::3], sections[2::3], sections[3::3]):
        header, tail = rest.split("</section>", 1)
        info = re.split(r'<div class="docblock"|</details>|<details |<h2 ', tail, maxsplit=1)[0]
        sig = plain(header.split('<h4 class="code-header">', 1)[1])
        yield name, ("required" if kind == "tymethod" else "provided") if trait else "inherent", sig, status(header, info)


def functions(index):
    table = re.search(r'<h2 id="functions(?:-\d+)?"[^>]*>.*?</h2><dl class="item-table">(.*?)</dl>',
                      index, re.S)
    if not table:
        raise ValueError("no functions section")
    links = re.findall(r'<dt[^>]*><a class="fn" href="fn\.(\w+)\.html"', table[1])
    if not links or len(links) != table[1].count("<dt"):
        raise ValueError("unrecognized function row or alias")
    return links


def item(key, kind, signature, state, page, owner, config):
    name = key.split("::")[-1]
    generics = re.search(r"\bfn " + name + r"(<.*?>)?\(", signature)
    if not generics:
        raise ValueError(key + " " + signature)
    params = generics[1] or ""
    args = config["arguments"].get(key)
    if not args and params and not params.startswith("<'"):
        # The selected pages use AsRef bounds with either one or two type parameters.
        if "AsRef<" not in signature:
            raise ValueError("configure type arguments for " + key)
        args = "&str, &str" if re.search(r", [A-Z]:", params) else "&str"
    if kind == "function":
        ref = key
    elif kind == "inherent":
        ref = key
    else:
        ref = f"<{owner} as {key.rsplit('::', 1)[0]}>::{name}"
    if args:
        ref += f"::<{args}>"
    return dict(state, page=page, kind=kind, generic=params or None,
                unsafe="unsafe fn " in signature, reference=ref, checked=[])


def inventory(root, config):
    hashes, pages, entries = {}, {}, {}
    paths = {path: None for path in config["types"]}
    for module, traits in config["extensions"].items():
        for trait in traits:
            paths[f"{module}/trait.{trait}"] = "std::" + module.split("/")[-1] + "::" + re.sub(r"Ext\d*$", "", trait)
    if set(config["previous"]) & paths.keys():
        raise ValueError("page already covered by 126")
    for path, receiver in paths.items():
        page = path + ".html"
        body = load(root, page, hashes)
        module, name = path.rsplit("/", 1)
        owner = "std::" + module.replace("/", "::") + "::" + name.split(".")[1]
        declaration, parent = definition(body)
        owner_params = re.match(r"pub (?:struct|enum|trait) \w+(<[^>]+>)?", declaration)
        if not owner_params:
            raise ValueError("unrecognized owner: " + page)
        pages[page] = dict(parent, owner=owner, receiver=receiver,
                           owner_generic=owner_params[1],
                           deref=re.findall(r'<h2 id="deref-methods-([^"]+)"', body),
                           iterator_impl='id="impl-Iterator-for-' in body, direct=0)
        for n, kind, signature, state in methods(body, receiver):
            key = f"{owner}::{n}"
            if key in entries:
                raise ValueError(key)
            if parent["stability"] != "stable":
                state["stability"] = parent["stability"]
            entries[key] = item(key, kind, signature, state, page, receiver, config)
            pages[page]["direct"] += 1
        if not pages[page]["direct"] and path != "fs/struct.ReadDir":
            raise ValueError("empty " + page)
    for module in config["modules"]:
        index = load(root, module + "/index.html", hashes)
        for name in functions(index):
            page = f"{module}/fn.{name}.html"
            signature, state = definition(load(root, page, hashes))
            key = "std::" + module.replace("/", "::") + "::" + name
            entries[key] = item(key, "function", signature, state, page, None, config)
    return dict(pages=pages, entries=entries, html_sha256=hashes)


def verify(report, archive):
    if sha(archive.read_bytes()) != STD_HASH:
        sys.exit("unexpected Windows standard library digest")
    cfg = json.loads((HERE / "wsl.json").read_text())["rust"]["targets"]
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        prefix = f"rust-std-1.100.1-{WIN}/rust-std-{WIN}/lib/rustlib/{WIN}/lib/"
        dest = tmp / "lib/rustlib" / WIN / "lib"
        dest.mkdir(parents=True)
        with tarfile.open(archive) as tf:
            for member in tf:
                if member.isfile() and member.name.startswith(prefix) and member.name.endswith((".rlib", ".rmeta")):
                    (dest / Path(member.name).name).write_bytes(tf.extractfile(member).read())
        for target in (WIN, LINUX):
            actual = subprocess.check_output(["rustc", "--print", "cfg", "--target", target], text=True)
            if not set(cfg[target]["cfg"]).issubset(actual.splitlines()):
                sys.exit("cfg mismatch")
            excluded = "std::os::unix::" if target == WIN else "std::os::windows::"
            selected = [v for k, v in report["entries"].items()
                        if v["stability"] == "stable" and not k.startswith(excluded)]
            refs = ["let _ = " + v["reference"] + ";" for v in selected]
            # Type-only evidence for ReadDir and inherited methods is kept out of the counts.
            refs += ["let _ = <std::fs::ReadDir as Iterator>::next;",
                     "let _ = <std::path::Components<'static> as Iterator>::next;",
                     "let _ = <std::ffi::OsString as std::ops::Deref>::deref;",
                     "let _ = <std::path::PathBuf as std::ops::Deref>::deref;"]
            compile_names(tmp, target, refs, tmp if target == WIN else None)
            for value in selected:
                value["checked"].append(target)


def main(archive):
    old = json.loads((HERE / "methods.json").read_text())
    compiler = subprocess.check_output(["rustc", "-Vv"], text=True)
    for field, expected in (("host", LINUX), ("commit-hash", old["compiler"]), ("release", old["version"])):
        if f"{field}: {expected}" not in compiler.splitlines():
            sys.exit("compiler mismatch")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    config = tomllib.loads((HERE / "paths.toml").read_text())
    for page in config["previous"]:
        if page + ".html" not in old["pages"]:
            sys.exit("missing 126 page: " + page)
    report = inventory(sysroot / "share/doc/rust/html/std", config)
    report.update(version=old["version"], compiler=old["compiler"], windows_std_sha256=STD_HASH,
                  previous_pages=[p + ".html" for p in config["previous"]], executed=[],
                  excluded=["trait implementations", "deref methods", "reexports", "other modules"])
    verify(report, archive)
    report["module_unavailable"] = {WIN: "std::os::unix", LINUX: "std::os::windows"}
    report["unchecked"] = {k: v["stability"] for k, v in report["entries"].items() if not v["checked"]}
    report["target_difference"] = {
        target: sorted(k for k, v in report["entries"].items() if v["checked"] == [target])
        for target in (WIN, LINUX)
    }
    report["compiled_counts"] = {
        target: sum(target in v["checked"] for v in report["entries"].values())
        for target in (WIN, LINUX)
    }
    report["not_verified"] = ["runtime semantics", "all generic instantiations",
                              "nightly availability", "other targets", "signature equivalence"]
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("paths.py WINDOWS_STD_TAR_XZ")
    main(Path(sys.argv[1]))
