"""156: pinned std::net declarations, without resolving names or opening sockets."""
import json
from pathlib import Path
import re
import subprocess
import sys

from methods import HERE, LINUX, STD_HASH, WIN
from paths import definition, load, methods, plain, status, verify

PAGES = [
    "enum.IpAddr", "struct.Ipv4Addr", "struct.Ipv6Addr", "enum.SocketAddr",
    "struct.SocketAddrV4", "struct.SocketAddrV6", "struct.TcpListener",
    "struct.TcpStream", "struct.UdpSocket", "enum.Shutdown", "trait.ToSocketAddrs",
]


def items(head, trait):
    # The 132 parser expects class="method". Keep the separate stability banner intact.
    yield from methods(head.replace('class="method deprecated"', 'class="method"'), trait)
    parts = re.split(r'<section id="(variant|associatedconstant|associatedtype)\.(\w+)"', head)
    for kind, name, part in zip(parts[1::3], parts[2::3], parts[3::3]):
        header, tail = part.split("</section>", 1)
        info = re.split(r'<div class="docblock"|<h2 |<details |<section ', tail)[0]
        yield name, kind, plain(header.split('class="code-header">', 1)[1]), status(header, info)


def reference(owner, name, kind, sig):
    if owner == "std::net::ToSocketAddrs":
        value = f"<std::net::SocketAddr as {owner}>::{name}"
        return f"std::mem::size_of::<{value}>" if kind == "associatedtype" else value
    suffix = "::<std::net::SocketAddr>" if "<A: ToSocketAddrs>" in sig else ""
    return f"{owner}::{name}{suffix}"


def main(archive):
    old = json.loads((HERE / "methods.json").read_text())
    compiler = subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
    for field, value in (("release", old["version"]), ("host", LINUX), ("commit-hash", old["compiler"])):
        if f"{field}: {value}" not in compiler:
            sys.exit("compiler mismatch")
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    report = dict(version=old["version"], compiler=old["compiler"], windows_std_sha256=STD_HASH,
                  html_sha256={}, entries={}, pages={}, executed=[])
    entries = report["entries"]
    for path in PAGES:
        page = f"net/{path}.html"
        owner = "std::net::" + path.split(".")[1]
        body = load(root / "share/doc/rust/html/std", page, report["html_sha256"])
        decl, parent = definition(body)
        report["pages"][page] = dict(parent, owner=owner)
        variants = []
        direct = re.split(r'<h2 id="(?:trait-implementations|implementors|'
                          r'synthetic-implementations|dyn-compatibility)', body)[0]
        for name, kind, signature, state in items(direct, path.startswith("trait.")):
            key = owner + "::" + name
            if key in entries:
                raise ValueError("duplicate " + key)
            if kind == "variant":
                variants.append(name)
            if parent["stability"] != "stable":
                state["stability"] = parent["stability"]
            entries[key] = dict(state, page=page, kind=kind, signature=signature, checked=[],
                                reference=reference(owner, name, kind, signature))
        # Independently check section ids, including methods with unexpected CSS classes.
        names = re.findall(r'\bid="(?:method|tymethod|variant|associatedconstant|associatedtype)\.(\w+)"', direct)
        rows = {k.split("::")[-1]: v for k, v in entries.items() if v["page"] == page}
        if not names or sorted(names) != sorted(rows):
            raise ValueError("declaration mismatch: " + page)
        if direct.count("stab deprecated") != sum(v["deprecated"] is not None for v in rows.values()):
            raise ValueError("deprecation mismatch: " + page)
        if path.startswith("enum.") and variants != re.findall(r"\b(\w+)(?:\(\w+\))?,", decl):
            raise ValueError("variant mismatch: " + page)
    verify(report, archive)
    report["compiled_counts"] = {t: sum(t in v["checked"] for v in entries.values()) for t in (WIN, LINUX)}
    report["unchecked"] = {k: v["stability"] for k, v in entries.items() if not v["checked"]}
    report["not_verified"] = ["other pages", "trait implementations", "all generic instantiations",
                              "nightly references", "runtime behavior", "other targets"]
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("net_api.py WINDOWS_STD_TAR_XZ")
    main(Path(sys.argv[1]))
