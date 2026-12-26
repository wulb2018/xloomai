"""Build trusted X source with the local checker and the host Rust toolchain."""
import argparse
import json
import platform
import re
import subprocess
import sys
from pathlib import Path

ORDERS = dict(relaxed="Relaxed", acquire="Acquire", release_order="Release",
              acq_rel="AcqRel", seq_cst="SeqCst")


def ident(name):
    if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", name):
        raise ValueError(f"invalid external name: {name}")
    return name


def var(name):
    # Local identifiers never appear literally in compiler input.
    return "v_" + name.encode().hex()


def value(arg):
    return f"{int(arg)}i64" if arg.isdecimal() else var(arg)


def operation(op, args, layouts):
    a, b, c = (args + [None, None])[:3]
    x = var(a)
    if op == "copy":
        return value(a)
    if op in ("add", "sub", "mul"):
        return f"{value(a)}.wrapping_{op}({value(b)})"
    if op in ("size_of", "align_of"):
        return f"{int(layouts[a][op[:-3]])}i64"
    if op == "allocate":
        h = {"system_heap": "None", "caller_heap": "heap"}[a]
        return f"Block::new({h},{int(b)},{int(c)})?"
    if op == "transfer":
        return x
    if op in ("release", "drop", "unlock"):
        return f"drop({x})"
    if op in ("borrow", "borrow_mut"):
        return f"{x}.words{'_mut' if op == 'borrow_mut' else ''}()"
    if op in ("load", "store"):
        slot = f"{x}[{int(b)//8}]"
        return slot if op == "load" else f"{slot} = {value(c)}"
    if op in ("spawn", "spawn_shared"):
        shared = "" if c is None else f"let shared = Arc::clone(&{var(c)});"
        extra = "" if c is None else ",shared"
        return (f"{{{shared} Task::start(move || "
                f"work_{ident(a)}(heap,{value(b)}{extra}))?}}")
    if op in ("join", "join_discard"):
        return f"{x}.finish()?"
    if op == "mutex_new":
        return f"Arc::new(Mutex::new({value(a)}))"
    if op == "lock":
        return f"{x}.lock().map_err(|_|5)?"
    if op == "locked_load":
        return f"*{x}"
    if op == "locked_store":
        return f"*{x} = {value(b)}"
    if op == "tls_new":
        return f"Slot::new({value(a)})?"
    if op == "tls_load":
        return f"{x}.load()"
    if op == "tls_store":
        return f"{x}.store({value(b)})?"
    if op == "atomic_new":
        return f"Arc::new(AtomicI64::new({value(a)}))"
    if op == "atomic_load":
        return f"{x}.load({ORDERS[b]})"
    if op in ("atomic_store", "atomic_add"):
        method = "store" if op == "atomic_store" else "fetch_add"
        return f"{x}.{method}({value(b)},{ORDERS[c]})"
    if op == "splat":
        return f"[{value(a)};2]"
    if op == "vector_add":
        return f"vector_add({x},{var(b)})"
    if op == "lane":
        return f"{x}[{int(b)}]"
    if op == "machine" and a in ("pause", "lfence"):
        return f'unsafe {{std::arch::asm!("{a}",options(nostack,preserves_flags))}}'
    raise ValueError(f"unsupported native operation: {op}")


HEADER = """#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct {
    void *ctx;
    void *(*get)(void *,size_t,size_t);
    void (*put)(void *,void *,size_t,size_t);
} XNativeHeap;
"""


def generate(ir, caller):
    layouts = {r["name"]: r for r in ir["records"]}
    rust = [Path(__file__).with_name("support.rs").read_text(encoding="utf8")]
    header = [HEADER]
    for fn in ir["functions"]:
        name = ident(fn["name"])
        names = list(map(var, fn["params"]))
        params = [f"{v}:i64" for v in names]
        if fn["shared"]:
            typ = {"SharedAtomic": "AtomicI64", "SharedMutex": "Mutex<i64>"}[fn["shared"]]
            params[-1] = f"{names[-1]}:Arc<{typ}>"
        rust.append(f"fn work_{name}(heap:Option<Heap>,{','.join(params)})->Answer {{")
        for item in fn["ops"]:
            op = item["op"]
            expr = operation(op, item["args"], layouts)
            prefix = ""
            if item.get("out"):
                prefix = f"let mut {var(item['out'])} = "
            elif item.get("result"):
                prefix = "let answer = "
            rust.append(f"    {prefix}{expr}; // X line {int(item['line'])}")
        rust.append("    Ok(answer)\n}")
        if not fn["export"]:
            continue
        c_types = ["int64_t"] * len(names)
        args = ["None", *names]
        if caller:
            params.insert(0, "provider:*const Heap")
            c_types.insert(0, "const XNativeHeap *")
            args[0] = "Some(h)"
        params.append("out:*mut i64")
        c_types.append("int64_t *")
        header.append(f"int32_t xn_{name}({', '.join(c_types)});")
        rust.append(f'#[no_mangle]\npub unsafe extern "C" fn xn_{name}({",".join(params)})->i32 {{')
        rust.append("    if out.is_null() || !out.is_aligned() {return 1}")
        if caller:
            rust.append("""    if provider.is_null() || !provider.is_aligned() {return 1}
    let h = provider.read();
    if h.get.is_none() || h.put.is_none() {return 1}""")
        rust.append(f"    match work_{name}({','.join(args)}) {{")
        rust.append("        Ok(v)=>{out.write(v);0}, Err(code)=>code,\n    }\n}")
    header.append("#ifdef __cplusplus\n}\n#endif")
    return "\n".join(rust)+"\n", "\n".join(header)+"\n"

MAIN = """
fn main() -> std::process::ExitCode {
    match work_entry(None) {
        Ok(value) => {println!("{value}"); std::process::ExitCode::SUCCESS}
        Err(code) => {eprintln!("native status {code}"); std::process::ExitCode::FAILURE}
    }
}
"""


def build():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("source", type=Path)
    p.add_argument("--out", required=True, type=Path, help="new directory")
    p.add_argument("--x", required=True, type=Path, help="trusted local x executable")
    p.add_argument("--caller-heap", action="store_true", help="library ABI with heap callbacks")
    p.add_argument("--scalar", action="store_true", help="use scalar lane operations")
    opts = p.parse_args()
    targets = {"win32": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}
    if sys.platform not in targets or platform.machine().lower() not in ("amd64", "x86_64"):
        p.error("requires x86-64 Windows MSVC or Linux GNU")
    target = targets[sys.platform]
    checked = subprocess.run([opts.x.resolve(strict=True), "native",
                              opts.source.resolve(strict=True), "--target", target],
                             stdout=subprocess.PIPE, check=True)
    ir = json.loads(checked.stdout)
    if (ir["format"], ir["target"], ir["unwind"]) != ("x-native-1", target, "forbidden"):
        p.error("unexpected checker output")
    if not opts.caller_heap and any(
            item["op"] == "allocate" and item["args"][0] == "caller_heap"
            for fn in ir["functions"] for item in fn["ops"]):
        p.error("caller_heap requires --caller-heap")
    rust, header = generate(ir, opts.caller_heap)
    out = opts.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    (out / "checked.json").write_bytes(checked.stdout)
    (out / "native.h").write_text(header, encoding="utf8")
    (out / "native.rs").write_text(rust, encoding="utf8")
    flags = ["rustc", "--edition=2021", "--target", target, "-Cpanic=abort",
             "-Cdebuginfo=2", "-Cforce-frame-pointers=yes", "-Dwarnings"]
    if opts.scalar:
        flags.extend(["--cfg", "scalar"])
    subprocess.run([*flags, "--crate-name", "xnative", "--crate-type=cdylib,staticlib",
                    "--emit=link,asm", "--print=native-static-libs", "native.rs"],
                   cwd=out, check=True)
    if not opts.caller_heap and any(f["name"] == "entry" for f in ir["functions"]):
        (out / "program.rs").write_text(rust + MAIN, encoding="utf8")
        subprocess.run([*flags, "program.rs"], cwd=out, check=True)
    print(out)


if __name__ == "__main__":
    try:
        build()
    except (KeyError, ValueError, OSError, subprocess.CalledProcessError) as exc:
        sys.exit(f"native build failed: {exc}")
