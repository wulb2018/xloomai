"""Link checked, straight-line X into a freestanding x86-64 ELF."""

import argparse
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys

HERE = Path(__file__).resolve().parent
TARGET = "x86_64-unknown-none"


def emit(ir):
    [entry] = ir["functions"]
    if entry["name"] != "entry" or entry["params"] or not entry["export"]:
        raise ValueError("expected a public zero-argument entry")
    records = {r["name"]: r for r in ir["records"]}
    slots = {}
    blocks = []
    body = []
    result = "-8(%rbp)"
    size = 16

    def value(arg):
        return "$" + str(int(arg)) if arg.isdecimal() else slots[arg]

    def release(slot, n, alignment):
        return [
            f"movq {slot}, %rdi",
            f"movq ${n}, %rsi",
            f"movq ${alignment}, %rdx",
            f"movq $0, {slot}",
            "call x_put",
        ]

    owners = {}
    for item in entry["ops"]:
        op, args = item["op"], item["args"]
        a, b, c = (args + [None, None])[:3]
        out = item.get("out")
        body.append(f"# X line {int(item['line'])}: {op}")
        if op in ("borrow", "borrow_mut", "transfer"):
            slots[out] = slots[a]
            if op == "transfer":
                owners[out] = owners.pop(a)
            continue
        if op == "release":
            del slots[a]
            continue
        if op == "drop":
            body.extend(release(*owners.pop(a)))
            continue
        if op == "store":
            body.extend(
                [
                    f"movq {slots[a]}, %rcx",
                    f"movq {value(c)}, %rax",
                    f"movq %rax, {int(b)}(%rcx)",
                ]
            )
            continue
        if item.get("result"):
            dest = result
        else:
            size += 8
            dest = slots[out] = f"-{size}(%rbp)"
        if op == "allocate" and a == "caller_heap":
            n, align = int(b), int(c)
            owners[out] = (dest, n, align)
            blocks.append(owners[out])
            body.extend(
                [
                    f"movq ${n}, %rdi",
                    f"movq ${align}, %rsi",
                    "call x_get",
                    "testq %rax, %rax",
                    "jz .Lfailed",
                    f"movq %rax, {dest}",
                    f"testq ${align - 1}, %rax",
                    "jnz .Lfailed",
                    "movq %rax, %rdi",
                    "xorl %eax, %eax",
                    f"movq ${n}, %rcx",
                    "rep stosb",
                ]
            )
            continue
        if op == "copy":
            body.append(f"movq {value(a)}, %rax")
        elif op in ("size_of", "align_of"):
            body.append(f"movq ${int(records[a][op[:-3]])}, %rax")
        elif op in ("add", "sub", "mul"):
            inst = {"add": "addq", "sub": "subq", "mul": "imulq"}[op]
            body.extend(
                [
                    f"movq {value(a)}, %rax",
                    f"movq {value(b)}, %rcx",
                    f"{inst} %rcx, %rax",
                ]
            )
        elif op == "load":
            body.extend([f"movq {slots[a]}, %rcx", f"movq {int(b)}(%rcx), %rax"])
        else:
            raise ValueError(f"unsupported operation: {op}")
        body.append(f"movq %rax, {dest}")
    size = (size + 15) & ~15
    if size > 49152 or owners:
        raise ValueError("insufficient stack or incomplete cleanup")
    lines = [
        ".text",
        ".global x_entry",
        "x_entry:",
        "pushq %rbp",
        "movq %rsp, %rbp",
        f"subq ${size}, %rsp",
    ]
    lines += [f"movq $0, {slot}" for slot, _, _ in blocks]
    lines += body + [f"movq {result}, %rax", "xorl %edx, %edx", "leave", "ret"]
    if blocks:
        lines.append(".Lfailed:")
        for block in reversed(blocks):
            lines.extend([f"cmpq $0, {block[0]}", "je 1f", *release(*block), "1:"])
        lines += ["xorl %eax, %eax", "movl $1, %edx", "leave", "ret"]
    return "\n".join(lines) + "\n"


def segments(data):
    """Accept only fixed-address, disjoint RX and RW loads."""
    if data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("expected ELF64 little endian")
    kind, machine, _, entry, ph, sh, _, _, stride, count, step, num, _ = (
        struct.unpack_from("<HHIQQQIHHHHHH", data, 16)
    )
    if (kind, machine, entry, stride, count, step) != (2, 62, 0x100000, 56, 2, 64):
        raise ValueError("unexpected executable, entry or program headers")
    loads = []
    for i, (mode, base, limit) in enumerate(
        [(5, 0x100000, 0x200000), (6, 0x200000, 0x4300000)]
    ):
        typ, flags, off, v, addr, length, mem, align = struct.unpack_from(
            "<IIQQQQQQ", data, ph + i * stride
        )
        if (
            (typ, flags, v, addr) != (1, mode, base, base)
            or not 0 < mem <= limit - base
            or length > mem
            or off + length > len(data)
            or off % 4096
            or align < 4096
        ):
            raise ValueError("invalid load segment")
        loads.append((base, mem, mode, data[off : off + length]))
    for i in range(num):
        _, typ, flags, address, offset, length, _, _, _, _ = struct.unpack_from(
            "<IIQQQQIIQQ", data, sh + i * step
        )
        if typ in (4, 6, 9, 11):
            raise ValueError("unexpected relocation or dynamic section")
        if flags & 2 and length:
            if not any(
                base <= address
                and address + length <= base + size
                and (not flags & 1 or mode == 6)
                and (not flags & 4 or mode == 5)
                for base, size, mode, _ in loads
            ):
                raise ValueError("section outside permitted segment")
        if typ == 2:
            for j in range(offset + 24, offset + length, 24):
                if not struct.unpack_from("<H", data, j + 6)[0]:
                    raise ValueError("undefined symbol")
    return loads


def build():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("source", type=Path)
    p.add_argument("--x", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument(
        "--arena", type=int, help="enable linked caller allocator with this many bytes"
    )
    p.add_argument(
        "--allocator-source", type=Path, help="trusted replacement for arena.s"
    )
    p.add_argument("--clang", help="use Clang integrated assembler instead of GNU as")
    p.add_argument("--ld", default=shutil.which("ld.lld") or "ld")
    opts = p.parse_args()
    if opts.allocator_source and opts.arena is None:
        p.error("--allocator-source requires --arena")
    if opts.arena is not None and not 0 <= opts.arena <= 67108864:
        p.error("arena outside 0..67108864")
    allocator = "none" if opts.arena is None else "caller"
    cmd = [
        opts.x.resolve(strict=True),
        "native",
        opts.source.resolve(strict=True),
        "--target",
        TARGET,
    ]
    if allocator == "caller":
        cmd += ["--allocator", "caller"]
    ir = json.loads(subprocess.check_output(cmd))
    if (ir["format"], ir["target"], ir["unwind"]) != (
        "x-native-1",
        TARGET,
        "forbidden",
    ) or ir["boot"] != dict(
        allocator=allocator, entry="entry", host=False, red_zone=False, stack_align=16
    ):
        p.error("unexpected boot contract")
    asm = emit(ir)
    out = opts.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    (out / "entry.s").write_text(asm, encoding="ascii")
    sources = [HERE / "start.s", out / "entry.s"]
    if opts.arena is not None:
        sources.append(
            opts.allocator_source.resolve(strict=True)
            if opts.allocator_source
            else HERE / "arena.s"
        )
    objects = []
    for source in sources:
        obj = out / f"part{len(objects)}.o"
        assembler = (
            [opts.clang, "--target=x86_64-none-elf", "-c"]
            if opts.clang
            else ["as", "--64"]
        )
        subprocess.run([*assembler, source, "-o", obj], check=True)
        objects.append(obj)
    temp = out / "entry.unchecked"
    subprocess.run(
        [
            opts.ld,
            "-m",
            "elf_x86_64",
            "-static",
            "--no-undefined",
            "--build-id=none",
            "--defsym",
            f"arena_bytes={opts.arena or 0}",
            "-T",
            HERE / "layout.ld",
            "-Map",
            out / "entry.map",
            "-o",
            temp,
            *objects,
        ],
        check=True,
    )
    for base, mem, mode, payload in segments(temp.read_bytes()):
        print(hex(base), "RX" if mode == 5 else "RW", len(payload), mem)
    temp.rename(out / "entry.elf")


if __name__ == "__main__":
    try:
        build()
    except (
        KeyError,
        ValueError,
        OSError,
        struct.error,
        subprocess.CalledProcessError,
    ) as e:
        sys.exit(f"bare build failed: {e}")
