"""Compare the 15 sampled rustdoc pages and check stable names using rustc 1.100.1."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
WIN = "x86_64-pc-windows-msvc"
LINUX = "x86_64-unknown-linux-gnu"
STD_HASH = "d0c5ef973943cc926f5d57716ffbaec82f94f30557da4607a668ba9b09b922a6"
PAGES = {
    "io/struct.Cursor": "io::Cursor<Vec<u8>>",
    "io/trait.Read": "io::Cursor<Vec<u8>>",
    "io/trait.Seek": "io::Cursor<Vec<u8>>",
    "io/trait.BufRead": "io::Cursor<Vec<u8>>",
    "io/trait.Write": "io::Cursor<Vec<u8>>",
    **{f"fs/struct.{n}": f"fs::{n}" for n in ("File", "OpenOptions")},
    **{f"process/struct.{n}": f"process::{n}" for n in ("Command", "Child", "Stdio", "ExitStatus")},
    **{f"os/{os}/{path}": ty for os in ("windows", "unix")
       for path, ty in (("process/trait.CommandExt", "process::Command"), ("fs/trait.FileExt", "fs::File"))},
}
GENERICS = {
    **{name: "&str" for name in ("open", "create", "create_new", "arg", "env_remove",
                                  "current_dir", "arg0", "raw_arg")},
    "args": "[&str; 1], &str", "env": "&str, &str", "envs": "[(&str, &str); 1], &str, &str",
    "chain": "std::io::Empty", "stdin": "std::process::Stdio",
    "stdout": "std::process::Stdio", "stderr": "std::process::Stdio",
    "pre_exec": "fn() -> std::io::Result<()>", "before_exec": "fn() -> std::io::Result<()>",
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def page(root, path, version):
    raw = (root / (path + ".html")).read_bytes()
    html = raw.decode()
    # rustdoc lists trait implementations below the inherent / trait definitions.
    body = re.split(r'<h2 id="(?:trait-implementations|implementors|synthetic-implementations)"', html)[0]
    parts = re.split(r'<section id="((?:ty)?method)\.(\w+)" class="method">', body)
    methods = {}
    for kind, name, rest in zip(parts[1::3], parts[2::3], parts[3::3]):
        header, sep, tail = rest.partition("</section>")
        if not sep or name in methods:
            raise ValueError((path, name))
        info = re.split(r'<(?:div class="docblock"|/details>|details |h2 )', tail)[0]
        since = re.search(r'Stable since Rust version ([\d.]+)', header)
        deprecated = re.search(r'Deprecated since ([\d.]+)', info)
        methods[name] = {
            "kind": ("required" if kind == "tymethod" else "provided") if "trait." in path else "inherent",
            "status": "unstable" if 'class="stab unstable"' in info else "stable",
            "since": since[1] if since else None,
            "deprecated": deprecated[1] if deprecated else ("unknown" if "stab deprecated" in info else None),
        }
    if not methods or f'data-rustdoc-version="{version} ' not in html:
        raise ValueError(path)
    return sha(raw), methods


def reference(path, name):
    owner = "std::" + PAGES[path]
    if "trait." in path:
        trait = "std::" + path.replace("trait.", "").replace("/", "::")
        owner = f"<{owner} as {trait}>"
    elif "<" in owner:
        owner = f"<{owner}>"
    args = GENERICS.get(name)
    if path == "fs/struct.OpenOptions" and name in ("create", "create_new"):
        args = None
    if path == "process/struct.Command" and name == "new":
        args = "&str"
    suffix = f"::<{args}>" if args else ""
    return f"let _ = {owner}::{name}{suffix};"


def compile_names(tmp, target, lines, sysroot=None):
    src = tmp / "names.rs"
    src.write_text("#![allow(deprecated, dead_code)]\nfn verify() {\n" + "\n".join(lines) + "\n}\n")
    cmd = ["rustc", "--edition=2021", "--crate-type=lib", "--emit=metadata",
           "--target", target, "--out-dir", str(tmp), str(src)]
    if sysroot:
        cmd.extend(["--sysroot", str(sysroot)])
    subprocess.run(cmd, check=True)
    other = "unix" if target == WIN else "windows"
    src.write_text(f"use std::os::{other}::{{fs::FileExt, process::CommandExt}};\n")
    negative = subprocess.run(cmd + ["--error-format=json"], capture_output=True, text=True)
    errors = [json.loads(line) for line in negative.stderr.splitlines()]
    if not negative.returncode or not any((e.get("code") or {}).get("code") == "E0433"
                                          and other in e["message"] for e in errors):
        sys.exit(f"opposite platform module check inconclusive: {target}")


def main(old, archive, source):
    lock = json.loads((HERE / "rust-1.100.1.json").read_text())
    source_hash = lock["archives"]["rust-src-*"]["sha256"]
    if sha(source.read_bytes()) != source_hash or sha(archive.read_bytes()) != STD_HASH:
        sys.exit("wrong Rust archive digest")
    with tarfile.open(source) as tf:
        member = "rust-src-1.100.1/rust-src/lib/rustlib/src/rust/library/std/src/os/windows/process.rs"
        text = tf.extractfile(member).read().decode()
        show = re.search(r'#\[stable\(feature = "windows_process_extensions_show_window", since = "([\d.]+)"\)\]\s+fn show_window', text)
        if not show:
            sys.exit("show_window attribute missing")
    version = subprocess.check_output(["rustc", "-Vv"], text=True)
    if "release: 1.100.1\n" not in version or f"host: {LINUX}" not in version:
        sys.exit("use the pinned Linux compiler")
    docs = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()) / "share/doc/rust/html/std"
    cfg = json.loads((HERE / "wsl.json").read_text())["rust"]["targets"]
    checks = {WIN: [], LINUX: []}
    report = {"version": "1.100.1", "previous": "1.95.0", "source_sha256": source_hash,
              "compiler": re.search(r"commit-hash: (\w+)", version)[1],
              "windows_std_sha256": STD_HASH, "show_window_source_since": show[1],
              "pages": {}, "unverified": ["runtime behavior", "other targets", "unlisted APIs",
                                         "nightly-only methods", "complete signature compatibility"]}
    for path in PAGES:
        digest, current = page(docs, path, "1.100.1")
        prior, previous = page(old, path, "1.95.0")
        targets = ([WIN] if path.startswith("os/windows/") else
                   [LINUX] if path.startswith("os/unix/") else [WIN, LINUX])
        for name, method in current.items():
            if method["status"] == "stable":
                for target in targets:
                    checks[target].append(reference(path, name))
        report["pages"][path + ".html"] = {
            "sha256": digest, "previous_sha256": prior, "stable_checked_on": targets,
            "methods": current, "previous_differences": {
                name: previous.get(name) for name in sorted(previous.keys() | current.keys())
                if current.get(name) != previous.get(name)}}
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        # Only copy verified rlib members into an isolated sysroot. No installer or linker.
        prefix = f"rust-std-1.100.1-{WIN}/rust-std-{WIN}/lib/rustlib/{WIN}/lib/"
        dest = tmp / "lib/rustlib" / WIN / "lib"
        dest.mkdir(parents=True)
        with tarfile.open(archive) as tf:
            for item in tf:
                if item.isfile() and item.name.startswith(prefix) and item.name.endswith((".rlib", ".rmeta")):
                    (dest / Path(item.name).name).write_bytes(tf.extractfile(item).read())
        for target, lines in checks.items():
            actual = subprocess.check_output(["rustc", "--print", "cfg", "--target", target], text=True)
            if not set(cfg[target]["cfg"]).issubset(actual.splitlines()):
                sys.exit("cfg mismatch")
            compile_names(tmp, target, lines, tmp if target == WIN else None)
    report["checked"] = {t: len(lines) for t, lines in checks.items()}
    report["module_unavailable"] = {WIN: "std::os::unix", LINUX: "std::os::windows"}
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("methods.py OLD_STD_HTML WINDOWS_STD_TAR_XZ RUST_SRC_TAR_XZ")
    main(*map(Path, sys.argv[1:]))
