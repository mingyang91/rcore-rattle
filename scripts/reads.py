#!/usr/bin/env python3
"""Run the parts of tests/reads.rs on a disk that is slow, or on one that cannot read some blocks.

Usage: python3 -I scripts/reads.py slow|errors IMAGE LOG QEMU [ARGUMENT]...

QEMU with its arguments boots a kernel whose initial process is the program, without a disk; the script adds the disk, which is IMAGE, and a QMP monitor.
`slow` has the program write its files, and then lets the disk begin only so many reads in a second; writes are as fast as ever. The machine then also has a
display. `errors` takes the disk that `slow` left, finds two blocks of the files on it, and has QEMU refuse to read them. The serial output goes to LOG.
"""

import pathlib
import struct
import sys

# With -I Python does not look here by itself.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from machine import Machine  # noqa: E402
from screen import HEIGHT, WIDTH, Screen  # noqa: E402

BLOCK = 512
# The time from one read of the disk to the next, in milliseconds, while the program measures.
APART = 200


def pace(machine: Machine, reads: int) -> None:
    """The disk begins so many reads in a second; 0 is as many as it can."""
    machine.ask("block_set_io_throttle", device="disk", bps=0, bps_rd=0, bps_wr=0, iops=0, iops_rd=reads, iops_wr=0)


def part(machine: Machine, name: str) -> str:
    machine.type(name + "\n")
    printed = machine.expect(b"done\r\n").decode()
    print(f"reads: {name}")
    return printed


def spans(printed: str, word: str) -> list[tuple[int, int]]:
    return [(int(line[1]), int(line[2])) for line in map(str.split, printed.splitlines()) if line and line[0] == word]


def computes(machine: Machine) -> None:
    """While one process waits for the disk, another one computes. Each read takes about APART, and in most of them the other process never stands still for
    half of that time. A kernel that looks at the disk again and again until the block is there stands still for all of it. On a busy computer some reads may
    look like that by chance, so only half of them count."""
    pace(machine, 1000 // APART)
    printed = part(machine, "computes")
    still = spans(printed, "still")
    rows = [(end - start, max([min(end, e) - max(start, s) for s, e in still], default=0)) for start, end in spans(printed, "read")]
    said = ", ".join(f"{took} ms ({max(stood, 0)})" for took, stood in rows)
    slow = [(took, stood) for took, stood in rows if took >= APART / 2]
    if not rows or 2 * len(slow) < len(rows):
        machine.fail(f"the disk was not slow, so nothing was measured; the reads took {said}")
    if 2 * sum(2 * stood < took for took, stood in slow) < len(slow):
        machine.fail(f"the process that computes stood still while another one waited for the disk; the reads took, and it stood still for, {said}")
    print(f"reads: they took, and the process that computes stood still for, {said}")


def draws(machine: Machine, file: pathlib.Path) -> None:
    """While one process waits for the disk, another one draws, and has the display show each picture before it draws the next. The reads get what is in the
    file, and the display shows the last picture. During most of the reads the display showed at least one picture from its first pixel to its last."""
    pace(machine, 1000 // APART)
    printed = part(machine, "draws")
    reads = spans(printed, "read")
    (n,), flushed = ([int(line.split()[1]) for line in printed.splitlines() if line.startswith(word)] for word in ("drew ", "flushed "))
    # A picture that is there before the read ends, and that the program began when the one before was there, after the read began.
    whole = [sum(start <= time <= end for time in flushed) - 1 for start, end in reads]
    said = ", ".join(f"{end - start} ms ({max(number, 0)})" for (start, end), number in zip(reads, whole))
    if not reads or 2 * sum(number > 0 for number in whole) < len(reads):
        machine.fail(f"the display showed too little while a process waited for the disk; the reads took, with so many pictures, {said}")
    last = b"".join(((i * 0x9E3779 + n * 0x123457) % 0x1000000).to_bytes(3, "big") for i in range(WIDTH * HEIGHT))
    Screen(machine, file).shows(f"picture {n}, drawn while another process read", last)
    print(f"reads: they took, and the display meanwhile showed whole pictures, {said}")


def signals(machine: Machine) -> None:
    """A signal comes in the middle of a read that waits for the disk. In at least half of the 12 reads the process ran its handler, and each got its block."""
    pace(machine, 1000 // APART)
    (during,) = (int(line.split()[1]) for line in part(machine, "signals").splitlines() if line.startswith("handled "))
    if during < 6:
        machine.fail(f"a handler ran during only {during} of 12 reads")
    print(f"reads: a handler ran during {during} of 12 reads, and each got its block")


def gone(machine: Machine) -> None:
    """In at least half of the 12 processes a thread's block was still on its way when the process ended. The program counts only those of which the times
    say so. It has counted 10 to 12, and none when the disk is not slow."""
    (waited,) = (int(line.split()[1]) for line in part(machine, "gone").splitlines() if line.startswith("waited "))
    if waited < 6:
        machine.fail(f"only {waited} of 12 processes ended while the block for one of their threads was on its way")
    print(f"reads: {waited} of 12 processes ended while the block for one of their threads was on its way")


def slow(machine: Machine, file: pathlib.Path) -> None:
    part(machine, "make")
    computes(machine)
    draws(machine, file)
    signals(machine)
    pace(machine, 50)
    for name in "cut", "shut":
        part(machine, name)
    gone(machine)
    pace(machine, 500)
    for name in "crowd", "mixed", "programs":
        part(machine, name)
    pace(machine, 0)
    for name in "crowd", "mixed", "gone":
        part(machine, name)


def sector(image: bytes, file: int, block: int) -> int:
    """Where a block of a file is, before the log, which may have copies. tests/reads.rs says what is in it."""
    content = struct.pack("<Q", 0x7265_6164_0000_0000 | file << 24 | block) * (BLOCK // 8)
    if image.count(content) != 1:
        raise SystemExit(f"block {block} of file {file} is among the files {image.count(content)} times")
    return image.index(content) // BLOCK


def main() -> None:
    kind, path, log, *command = sys.argv[1:]
    drive = f"if=none,id=disk,driver=raw,file.driver=file,file.filename={path}"
    if kind == "errors":
        image = pathlib.Path(path).read_bytes()[: -64 * BLOCK]
        drive = f"if=none,id=disk,driver=raw,file.driver=blkdebug,file.image.driver=file,file.image.filename={path}"
        for i, (where, once) in enumerate([(sector(image, 0, 3), "off"), (sector(image, 1, 5), "on")]):
            drive += f",file.inject-error.{i}.event=read_aio,file.inject-error.{i}.sector={where},file.inject-error.{i}.once={once}"
    else:
        command += ["-device", "virtio-gpu-device,bus=virtio-mmio-bus.6"]
    machine = Machine([*command, "-drive", drive])
    try:
        machine.ready(b"ready to read")
        if kind == "slow":
            slow(machine, pathlib.Path(log + ".ppm"))
        else:
            part(machine, "errors")
        machine.type("end\n")
        machine.expect(b"the initial process exited")
        machine.qemu.wait(60)
    finally:
        machine.end(log)
    print(f"the program read what it should ({kind})")


if __name__ == "__main__":
    main()
