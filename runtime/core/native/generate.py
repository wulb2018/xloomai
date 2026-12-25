"""Generate a trusted, statically linked NativeApi adapter from x abi format 2."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

WINDOWS = "x86_64-pc-windows-msvc"
LINUX = "x86_64-unknown-linux-gnu"


def checked(condition, message):
    if not condition:
        raise ValueError(message)


def command(*args):
    result = subprocess.run(args, capture_output=True, timeout=60)
    checked(result.returncode == 0, result.stderr.decode("utf-8", "replace").strip())
    return result.stdout.decode("utf-8").replace("\r\n", "\n")


class Bridge:
    """Records have length-prefixed wire fields, without C padding."""

    def __init__(self, report, dynamic=False):
        self.dynamic = dynamic
        self.records = {r["name"]: r for r in report["records"]}
        self.width = {}
        self.definitions = {}
        for n, names in [(1, "int8_t,uint8_t,signed char,unsigned char"),
                         (2, "int16_t,uint16_t,short,unsigned short"),
                         (4, "int32_t,uint32_t,int,unsigned int,float"),
                         (8, "int64_t,uint64_t,long long,unsigned long long,double,"
                             "ptrdiff_t,intptr_t,uintptr_t,size_t"),
                         (4 if report["target"] == WINDOWS else 8, "long,unsigned long")]:
            self.width.update(dict.fromkeys(names.split(","), n))

    def size(self, t):
        if t not in self.width:
            # A list carries an element count. A record carries a body byte count.
            self.width[t] = 4 + sum(
                self.size(f["type"]) * (f["count"] or 1) + (4 if f["count"] else 0)
                for f in self.records[t]["fields"])
        return self.width[t]

    def transfer(self, mode, t, expr):
        read = mode == "get"
        pointer = "xrb_src" if read else "xrb_dst"
        if t not in self.records:
            pair = f"&({expr}), *{pointer}" if read else f"*{pointer}, &({expr})"
            return f"memcpy({pair}, sizeof({t})); *{pointer} += sizeof({t});"
        name = f"xrb_{mode}_{t}"
        if name not in self.definitions:
            qualifier = "" if read else "const "
            kind = "const " if read else ""
            lines = [f"static int {name}({kind}uint8_t **{pointer}, {qualifier}{t} *v) {{"]
            guard = "if (!xrb_count(xrb_src, %d)) return 0;" if read else "xrb_put(xrb_dst, %d);"
            lines.append("    " + guard % (self.size(t) - 4))
            for f in self.records[t]["fields"]:
                field = 'v->' + f["name"]
                if f["count"]:
                    n = f["count"]
                    lines.append("    " + guard % n)
                    lines.append(f"    for (size_t i = 0; i < {n}; ++i) {{")
                    lines.append("        " + self.transfer(mode, f["type"], field + "[i]"))
                    lines.append("    }")
                else:
                    lines.append("    " + self.transfer(mode, f["type"], field))
            self.definitions[name] = "\n".join(lines + ["    return 1;", "}"])
        return f"if (!{name}({pointer}, &({expr}))) return 0;"

    def case(self, fn, index):
        args, lines = [], []
        result = fn["returns"]
        out = None
        stack = 0
        for i, p in enumerate(fn["params"]):
            v, t, mode = f"xrb_arg{i}", p["type"], p["mode"]
            if mode == "value":
                n = self.size(t)
                stack += max(n, self.records.get(t, {}).get("size", 0))
                lines += [f"if (xrb_left < {n}) return 0;", f"xrb_left -= {n};",
                          f"{t} {v} = {{0}};", self.transfer("get", t, v)]
            elif mode in ("bytes", "bytes_or_null"):
                # Even an empty non-null input must have a real backing byte.
                empty = "NULL" if mode == "bytes_or_null" else "&xrb_empty"
                lines += ["if (xrb_left < 4) return 0;", "xrb_left -= 4;",
                          f"uint32_t {v}_n;", f"memcpy(&{v}_n, *xrb_src, 4); *xrb_src += 4;",
                          f"if (xrb_left < {v}_n) return 0;",
                          f"const uint8_t *{v} = {v}_n ? *xrb_src : {empty};",
                          f"*xrb_src += {v}_n; xrb_left -= {v}_n;"]
            elif mode == "length":
                v = f"(size_t)xrb_arg{i-1}_n"
            elif mode == "out":
                out = t
                lines.append(f"{t} xrb_value;")
                v = "&xrb_value"
            else:
                raise ValueError(f"unsupported parameter mode: {mode}")
            args.append(v)
        count = 0 if result == "void" else self.size(out or result)
        stack += max(count, self.records.get(out or result, {}).get("size", 0))
        checked(stack <= 65536, "by-value data exceeds 64 KiB")
        capacity = 1 + max(count, 4) if out else count
        name = fn["name"]
        if self.dynamic:
            name = "xrb_function"
            ptr = fn["c_type"].replace("(*)", "(*xrb_function)")
            lines += [f"{ptr};", '_Static_assert(sizeof(xrb_function) == sizeof(void *), "function pointer");',
                      f"memcpy(&xrb_function, &xrb_symbols[{index}], sizeof(xrb_function));"]
        call = name + "(" + ", ".join(args) + ")"
        lines.append(f"if (xrb_left || xrb_capacity != {capacity}) return 0;")
        if out:
            lines += [f"int xrb_status = {call};", "if (xrb_status != 0) {",
                      "    *(*xrb_dst)++ = 1;", "    memcpy(*xrb_dst, &xrb_status, 4);",
                      "    *xrb_dst += 4;", "    return 1;", "}", "*(*xrb_dst)++ = 0;"]
        elif result == "void":
            lines.append(call + ";")
        else:
            lines.append(f"{result} xrb_value = {call};")
        if count:
            lines.append(self.transfer("put", out or result, "xrb_value"))
        body = "\n".join("        " + line for line in lines)
        return f"    case {index}: {{\n{body}\n        return 1;\n    }}", capacity

    def emit(self, functions, symbol):
        cases, caps = zip(*(self.case(f, i) for i, f in enumerate(functions)))
        helpers = "\n".join(self.definitions.values())
        body = "\n".join(cases)
        prefix = ""
        if "xrb_empty" in body:
            prefix += "static const uint8_t xrb_empty = 0;\n"
        if "xrb_count(" in helpers:
            prefix += """static int xrb_count(const uint8_t **src, uint32_t expected) {
    uint32_t n;
    memcpy(&n, *src, 4); *src += 4;
    return n == expected;
}
"""
        if "xrb_put(" in helpers:
            prefix += """static void xrb_put(uint8_t **dst, uint32_t n) {
    memcpy(*dst, &n, 4); *dst += 4;
}
"""
        extra = "void *const *xrb_symbols, " if self.dynamic else ""
        actual = "xrb_symbols, " if self.dynamic else ""
        return f"""{prefix}{helpers}
static int xrb_call({extra}size_t member, const uint8_t **xrb_src, size_t xrb_left,
                    uint8_t **xrb_dst, size_t xrb_capacity) {{
    (void)xrb_src; (void)xrb_dst;
    switch (member) {{
{body}
    default: return 0;
    }}
}}

size_t {symbol}({extra}size_t member, const uint8_t *input, size_t length,
                uint8_t *output, size_t capacity) {{
    uint8_t *cursor = output;
    if (!xrb_call({actual}member, &input, length, &cursor, capacity)) return SIZE_MAX;
    return (size_t)(cursor - output);
}}
""", caps


def rust(symbol, caps, target, xir):
    system = 'target_os = "windows", target_env = "msvc"' if target == WINDOWS else \
             'target_os = "linux", target_env = "gnu"'
    return f'''#[cfg(not(all(target_arch = "x86_64", {system})))]
compile_error!("NativeApi target mismatch");

unsafe extern "C" {{
    fn {symbol}(member: usize, input: *const u8, length: usize,
        output: *mut u8, capacity: usize) -> usize;
}}

fn invoke(member: usize, input: &[u8]) -> Result<Vec<u8>, String> {{
    let capacities: &[usize] = &{list(caps)};
    let &cap = capacities.get(member).ok_or("unknown native member")?;
    let mut output = vec![0u8; cap.max(1)];
    // The paired C stub checks the whole input and exact writable capacity.
    let used = unsafe {{
        {symbol}(member, input.as_ptr(), input.len(), output.as_mut_ptr(), cap)
    }};
    if used > cap {{return Err("native value layout mismatch".into())}}
    output.truncate(used);
    Ok(output)
}}

/// # Safety
/// Link the matching trusted C implementation. All calls must be thread-safe,
/// return synchronously and obey the declared buffer and output contracts.
pub unsafe fn adapter() -> Result<x_runtime::NativeAdapter, String> {{
    x_runtime::NativeAdapter::new(r##"{xir}"##, invoke)
}}
'''


def bound_rust(symbol, caps, target, xir):
    system = 'target_os = "windows", target_env = "msvc"' if target == WINDOWS else \
             'target_os = "linux", target_env = "gnu"'
    return f'''#[cfg(not(all(target_arch = "x86_64", {system})))]
compile_error!("binding target mismatch");

unsafe extern "C" {{
    fn {symbol}(symbols: *const *mut std::ffi::c_void, member: usize,
        input: *const u8, length: usize, output: *mut u8, capacity: usize) -> usize;
}}

/// # Safety
/// The host must audit this binding, its artifact and the immutable installation
/// directory. The worker process provides fault isolation, not a hostile-code sandbox.
pub unsafe fn binding() -> x_runtime::binding::Binding {{
    unsafe {{ x_runtime::binding::Binding::new(
        "BINDING_DIGEST", "ARTIFACT_DIGEST", x_runtime::binding::Mode::BINDING_MODE,
        &BINDING_PERMISSIONS, &BINDING_SYMBOLS, &{list(caps)},
        r##"{xir}"##, {symbol})
    }}
}}
'''


def generate(args, dynamic=False):
    checked(re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*", args.module), "invalid module")
    checked(re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]*\.h", args.header), "expected header basename")
    with tempfile.TemporaryDirectory() as d:
        # Freeze the source for all three passes of the official validator.
        spec = Path(d) / "abi.json"
        spec.write_bytes(args.spec.read_bytes())
        base = [args.x, "abi", spec, "--target", args.target, "--emit"]
        report = json.loads(command(*base, "json"))
        checked(report["version"] == 2, "expected format 2")
        source = command(*base, "x")
        checks = command(*base, "c-check")
        probe = Path(d) / (args.module + ".x")
        probe.write_text(source + "\n/// Contract.\nstrand XrbContract @1 {\n"
                         "    need binding: NativeApi@1\n}\n", encoding="utf-8")
        lowered = command(args.x, "lower", probe)
    start = lowered.find("\n\n")
    end = lowered.find("\nstrand ")
    checked(0 < start < end and f'iface "{args.module}.NativeApi" @1' in lowered[:end],
            "missing lowered NativeApi")
    xir = f'xir 0.2\nunit "{args.module}" library' + lowered[start:end]
    bridge = Bridge(report, dynamic)
    key = hashlib.sha256((args.header + xir + checks + json.dumps(report, sort_keys=True)).encode()).hexdigest()
    symbol = ("xrb_dyn_" if dynamic else "xrb_v1_") + key[:32]
    body, caps = bridge.emit(report["functions"], symbol)
    c = f'#include <string.h>\n#include "{args.header}"\n{checks}\n{body}'
    files = {args.module + ".x": source, "adapter.xir": xir, "adapter.c": c,
             "adapter.rs": (bound_rust if dynamic else rust)(symbol, caps, args.target, xir)}
    args.out.mkdir(parents=True, exist_ok=False)
    for name, text in files.items():
        (args.out / name).write_bytes(text.encode("utf-8"))
    return symbol, report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spec", type=Path)
    parser.add_argument("--x", type=Path, required=True)
    parser.add_argument("--target", choices=[WINDOWS, LINUX], required=True)
    parser.add_argument("--module", required=True)
    parser.add_argument("--header", required=True)
    parser.add_argument("--out", type=Path, required=True)
    try:
        generate(parser.parse_args())
    except (ValueError, OSError, subprocess.TimeoutExpired) as err:
        parser.error(str(err))
