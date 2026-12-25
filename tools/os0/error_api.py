"""150: extend the pinned rustdoc inventory, without modifying earlier snapshots."""
import json
from pathlib import Path
import re
import subprocess
import sys

from methods import HERE, LINUX, STD_HASH, WIN
from paths import definition, load, methods, status, verify

PAGES = {
    "io/struct.Error": "std::io::Error",
    "io/enum.ErrorKind": "std::io::ErrorKind",
    "os/unix/process/trait.ExitStatusExt": "std::os::unix::process::ExitStatusExt",
    "os/windows/process/trait.ExitStatusExt": "std::os::windows::process::ExitStatusExt",
    "os/windows/process/trait.ExitCodeExt": "std::os::windows::process::ExitCodeExt",
}


def variants(body, declaration):
    pieces = re.split(r'<section id="variant\.(\w+)" class="variant">', body)
    # Check against this document's own declaration, not a fixed number of variants.
    names = re.findall(r"\b(\w+),", declaration)
    if not names or names != pieces[1::2] or len(names) != len(set(names)):
        raise ValueError("rustdoc variant list differs from declaration")
    for name, part in zip(names, pieces[2::2]):
        head, tail = part.split("</section>", 1)
        info = re.split(r'<div class="docblock"|<h2 |<details ', tail, maxsplit=1)[0]
        yield name, "variant", name, status(head, info)


def reference(owner, name):
    if owner.endswith("Ext"):
        ty = "ExitCode" if owner.endswith("ExitCodeExt") else "ExitStatus"
        return f"<std::process::{ty} as {owner}>::{name}"
    args = {"new": "<&str>", "other": "<&str>", "downcast": "<std::io::Error>"}
    return owner + "::" + name + ("::" + args[name] if name in args else "")


def main(archive):
    old = json.loads((HERE / "methods.json").read_text())
    compiler = subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
    for key, value in (("release", old["version"]), ("commit-hash", old["compiler"]), ("host", LINUX)):
        if f"{key}: {value}" not in compiler:
            sys.exit("expected the 126 compiler")
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    prior = "process/struct.ExitStatus.html"
    if prior not in old["pages"]:
        sys.exit("missing 126 ExitStatus page")
    report = dict(version=old["version"], compiler=old["compiler"], previous_page=prior,
                  windows_std_sha256=STD_HASH, html_sha256={}, pages={}, entries={}, executed=[])
    entries = report["entries"]
    for path, owner in PAGES.items():
        page = path + ".html"
        body = load(root / "share/doc/rust/html/std", page, report["html_sha256"])
        decl, parent = definition(body)
        report["pages"][page] = dict(parent, owner=owner, non_exhaustive="#[non_exhaustive]" in decl)
        rows = variants(body, decl) if owner.endswith("ErrorKind") else methods(body, "trait." in path)
        for name, kind, signature, state in rows:
            key = owner + "::" + name
            if key in entries:
                raise ValueError("duplicate " + key)
            if parent["stability"] != "stable":
                state["stability"] = parent["stability"]
            entries[key] = dict(state, page=page, kind=kind, signature=signature,
                                reference=reference(owner, name), checked=[])
        if not any(v["page"] == page for v in entries.values()):
            raise ValueError("missing definitions: " + page)
    verify(report, archive)
    report["compiled_counts"] = {t: sum(t in v["checked"] for v in entries.values()) for t in (WIN, LINUX)}
    report["unchecked"] = {k: v["stability"] for k, v in entries.items() if not v["checked"]}
    report["not_verified"] = ["future or hidden variants", "all generic arguments",
                              "nightly references", "runtime behavior", "other targets"]
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("error_api.py WINDOWS_STD_TAR_XZ")
    main(Path(sys.argv[1]))
