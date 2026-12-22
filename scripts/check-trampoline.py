#!/usr/bin/env python3
"""Compare the trampoline in the linked kernel image with the tables in kernel/src/trampoline.rt.

Usage: python3 -I scripts/check-trampoline.py KERNEL_ELF [TABLES]   (OBJDUMP names the disassembler)

The tables are read from the source text and the instructions from a disassembler, so neither the
erased crate nor tools/trampoline-asm takes part. The image must hold exactly the instructions of
__alltraps at the start of the trampoline's page and those of __restore right after, each four bytes
long, and the trap entries must lie as __alltraps expects them.
"""

import os
import re
import subprocess
import sys

# How GNU objdump and llvm-objdump write each instruction with `-M no-aliases,numeric`.
FORMS = {
    "Csrrw": "csrrw x{0},{1},x{2}",
    "Csrr": "csrrs x{0},{1},x0",
    "SfenceVma": "sfence.vma x0,x0",
    "Addi": "addi x{0},x{1},{2}",
    "Ld": "ld x{0},{1}(x{2})",
    "Sd": "sd x{0},{1}(x{2})",
    "Jr": "jalr x0,0(x{0})",
    "Sret": "sret",
}


def table(source: str, name: str) -> list[str]:
    head, body = re.search(rf"^pub const {name}: \[Instr; (\d+)\] = \[\n(.*?)^\];", source, re.M | re.S).groups()
    listing = []
    for line in body.splitlines():
        kind, operands = re.fullmatch(r"    Instr::(\w+)(?:\((.*)\))?,", line).groups()
        listing.append(FORMS[kind].format(*(o.replace("Csr::", "").lower() for o in (operands or "").split(", "))))
    if len(listing) != int(head):
        sys.exit(f"{name} has {len(listing)} instructions, not {head}")
    return listing


def main() -> None:
    elf = sys.argv[1]
    tables = sys.argv[2] if len(sys.argv) > 2 else "kernel/src/trampoline.rt"
    with open(tables, encoding="utf-8") as file:
        source = file.read()
    alltraps, restore = table(source, "ALLTRAPS"), table(source, "RESTORE")
    objdump = [os.environ.get("OBJDUMP", "riscv64-linux-gnu-objdump")]

    symbols = {}
    for line in subprocess.run([*objdump, "-t", elf], capture_output=True, text=True, check=True).stdout.splitlines():
        if fields := re.match(r"([0-9a-f]{16}) .* (\S+)$", line):
            symbols[fields[2]] = int(fields[1], 16)
    start = symbols["strampoline"]
    places = {
        "strampoline": start // 4096 * 4096,
        "__alltraps": start,
        "__restore": start + 4 * len(alltraps),
        "__trampoline_end": start + 4 * (len(alltraps) + len(restore)),
        "__trap_entry": symbols["__trap_entry"] // 4 * 4,
        "__kernel_trap": symbols["__trap_entry"] + 4,
    }
    wrong = [f"{name} is at {symbols[name]:#x}, not {at:#x}" for name, at in places.items() if symbols[name] != at]

    end = max(places["__trampoline_end"], symbols["__trampoline_end"])
    command = [*objdump, "-d", "-M", "no-aliases,numeric", f"--start-address={start:#x}", f"--stop-address={end:#x}", elf]
    found = {}
    for line in subprocess.run(command, capture_output=True, text=True, check=True).stdout.splitlines():
        if fields := re.match(r"\s*([0-9a-f]+):\s+((?:[0-9a-f]{2,8} )+)\s*(.*)", line):
            size = len(fields[2].replace(" ", "")) // 2
            text = re.sub(r",\s+", ",", re.sub(r"\s+", " ", re.sub(r"\s*[#<].*", "", fields[3]))).strip()
            text = re.sub(r"\b0x[0-9a-f]+", lambda number: str(int(number[0], 16)), text)
            found[int(fields[1], 16)] = f"{text} ({size} bytes)"
    expected = {start + 4 * n: f"{text} (4 bytes)" for n, text in enumerate(alltraps + restore)}
    for at in sorted(found.keys() | expected.keys()):
        if found.get(at) != expected.get(at):
            wrong.append(f"{at:#x}: the image has {found.get(at)}, the table {expected.get(at)}")
    if wrong:
        sys.exit("\n".join(wrong))
    print(f"the image holds the {len(alltraps)} + {len(restore)} instructions of the tables")


if __name__ == "__main__":
    main()
