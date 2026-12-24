#!/usr/bin/env python3
"""Compare the trampoline in the linked kernel image with the tables in kernel/src/trampoline.rt.

Usage: python3 -I scripts/check-trampoline.py KERNEL_ELF [TABLES]   (OBJDUMP names the disassembler)

The tables are read from the source text and the instructions from a disassembler, so neither the
erased crate nor tools/trampoline-asm takes part. The image must hold exactly the instructions of
__alltraps at the start of the trampoline's page and those of __restore right after, each four bytes
long. Beyond the tables it checks what the proof leaves to the image: the theorems are about these
tables, the trap entries lie where __alltraps expects them and jump to the glue's handlers, and no
other code uses gp or tp (x3 and x4), which hold the user's values after a trap. Code that the
disassembler does not know could use them, so there must be none. Zero bytes are the exception: a
disassembler prints a run of them as `...`, with no address, and they are no legal instruction.

Last, it looks for the store-conditional that ends the hart's load reservation on the way to user mode (TRUST.md A25).
Only trap_return in the glue executes fence.i, and wherever the compiler put a copy of it, the next two instructions
must be the sc.d and the jump to __restore. It does not check which address the sc.d and the jump use.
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


def disassemble(objdump: str, elf: str) -> dict[int, tuple[str, int]]:
    """The text and the size of each instruction of the image, by address; no text if it can't be read."""
    listing = subprocess.run([objdump, "-d", "-M", "no-aliases,numeric", elf], capture_output=True, text=True, check=True)
    found = {}
    for line in listing.stdout.splitlines():
        if fields := re.match(r"\s*([0-9a-f]+):\s+((?:[0-9a-f]{2,8} )+)\s*(.*)", line):
            text = re.sub(r",\s+", ",", re.sub(r"\s+", " ", re.sub(r"\s*[#<].*", "", fields[3]))).strip()
            # The target of a jump is an address in hexadecimal, with 0x or without.
            text = re.sub(r"^jal x0,(?:0x)?([0-9a-f]+)$", lambda jump: f"jal x0,{int(jump[1], 16)}", text)
            text = re.sub(r"\b0x[0-9a-f]+", lambda number: str(int(number[0], 16)), text)
            found[int(fields[1], 16)] = (text, len(fields[2].replace(" ", "")) // 2)
        elif fields := re.match(r"\s*([0-9a-f]+):", line):
            found[int(fields[1], 16)] = ("", 0)
    return found


def main() -> None:
    elf = sys.argv[1]
    tables = sys.argv[2] if len(sys.argv) > 2 else "kernel/src/trampoline.rt"
    with open(tables, encoding="utf-8") as file:
        source = file.read()
    alltraps, restore = table(source, "ALLTRAPS"), table(source, "RESTORE")
    if not re.search(r"^pub fn code\(\) -> Code\n(?:    ensures .*\n)+\{\n    Code \{ alltraps: ALLTRAPS, restore: RESTORE \}\n\}", source, re.M):
        sys.exit("code(), which the theorems are about, does not return ALLTRAPS and RESTORE as they are")
    objdump = os.environ.get("OBJDUMP", "riscv64-linux-gnu-objdump")

    symbols = {}
    for line in subprocess.run([objdump, "-t", elf], capture_output=True, text=True, check=True).stdout.splitlines():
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

    expected = {start + 4 * n: text for n, text in enumerate(alltraps + restore)}
    for name, handler in ("__trap_entry", "trap_handler"), ("__kernel_trap", "trap_from_kernel"):
        expected[symbols[name]] = f"jal x0,{symbols.get(handler)}"
    found = disassemble(objdump, elf)
    end = max(places["__trampoline_end"], symbols["__trampoline_end"])
    for at in sorted(expected.keys() | {at for at in found if start <= at < end}):
        if found.get(at) != (expected.get(at), 4):
            wrong.append(f"{at:#x}: the image has {found.get(at)}, the table {expected.get(at)} in 4 bytes")
    for at, (text, _) in found.items():
        if at not in expected and re.search(r"^$|^\.|\bx[34]\b", text):
            wrong.append(f"{at:#x}: {text or 'an unknown instruction'} uses gp or tp outside the trampoline, or may")
    order = sorted(found)
    returns = [n for n, at in enumerate(order) if found[at][0].startswith("fence.i")]
    if not returns:
        wrong.append("no fence.i, so no trap_return")
    for n in returns:
        after = " ; ".join(found[at][0] for at in order[n + 1 : n + 3])
        if not re.fullmatch(r"sc\.d x0,x0,\(x\d+\) ; (jalr x0,0\(x\d+\)|c\.jr x\d+)", after):
            wrong.append(f"{order[n]:#x}: after fence.i come <{after}>, not an sc.d and the jump to __restore")
    if wrong:
        sys.exit("\n".join(wrong))
    print(f"the image holds the {len(alltraps)} + {len(restore)} instructions of the tables, and an sc.d before each return to user mode")


if __name__ == "__main__":
    main()
