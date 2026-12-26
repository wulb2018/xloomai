"""Observe a locally built image in an isolated long-mode CPU, without devices."""

import argparse
import json
from pathlib import Path
import struct
import unicorn as uc
from unicorn import x86_const as reg
from build import segments


def run():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("image", type=Path)
    p.add_argument(
        "--vector", type=int, help="transfer through the selected IDT gate at entry"
    )
    p.add_argument("--instructions", type=int, default=2_000_000)
    args = p.parse_args()
    if args.vector is not None and not 0 <= args.vector < 256:
        p.error("expected a byte vector")
    if not 1 <= args.instructions <= 100_000_000:
        p.error("invalid instruction budget")
    cpu = uc.Uc(uc.UC_ARCH_X86, uc.UC_MODE_64)
    for base, size, mode, payload in segments(args.image.read_bytes()):
        cpu.mem_map(
            base,
            (size + 4095) & ~4095,
            uc.UC_PROT_READ | (uc.UC_PROT_EXEC if mode == 5 else uc.UC_PROT_WRITE),
        )
        if payload:
            cpu.mem_write(base, payload)
    cpu.mem_map(0x8000, 4096, uc.UC_PROT_READ)
    cpu.mem_write(0x8008, struct.pack("<Q", 0x00AF9B000000FFFF))
    cpu.reg_write(reg.UC_X86_REG_GDTR, (0, 0x8000, 15, 0))
    cpu.reg_write(reg.UC_X86_REG_CS, 8)
    read = cpu.reg_read
    # Stop at the first call, after startup has initialized the IDT and stack.
    state = {}

    def enter(mu, addr, size, _):
        if size == 5 and mu.mem_read(addr, 1) == b"\xe8":
            state["call"] = addr
            mu.emu_stop()

    hook = cpu.hook_add(uc.UC_HOOK_CODE, enter)
    cpu.emu_start(0x100000, 0, timeout=2_000_000, count=10000)
    cpu.hook_del(hook)
    stack = read(reg.UC_X86_REG_RSP)
    _, table, limit, _ = read(reg.UC_X86_REG_IDTR)
    if (
        stack % 16
        or limit != 4095
        or table + 4096 + 65536 != stack
        or "call" not in state
    ):
        p.error("invalid startup state")
    start = state["call"]
    for i in range(256):
        lo, cs, attrs, mid, high, reserved = struct.unpack(
            "<HHHHII", cpu.mem_read(table + 16 * i, 16)
        )
        handler = lo | (mid << 16) | (high << 32)
        if cs != 8 or attrs != 0x8E00 or reserved or not 0x100000 <= handler < 0x200000:
            p.error("invalid interrupt gate")
        if i == args.vector:
            # These terminal handlers discard the frame and never iret.
            # This is a synthetic dispatch, not a hardware interrupt.
            start = handler
    cpu.emu_start(start, 0, timeout=5_000_000, count=args.instructions)
    ip = read(reg.UC_X86_REG_RIP)
    if cpu.mem_read(ip - 1, 1) != b"\xf4" or read(reg.UC_X86_REG_RSP) != stack:
        p.error("no balanced halt within budget")
    print(
        json.dumps(
            dict(
                status=read(reg.UC_X86_REG_RDX),
                value=struct.unpack("<q", struct.pack("<Q", read(reg.UC_X86_REG_RAX)))[
                    0
                ],
                stack=hex(stack),
                idt=hex(table),
                vector=args.vector,
            )
        )
    )


if __name__ == "__main__":
    run()
