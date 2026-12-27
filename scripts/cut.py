#!/usr/bin/env python3
"""Boot a machine, and end it in the middle of a call that writes to the disk.

Usage: python3 -I scripts/cut.py TEXT WRITES LOG QEMU [ARGUMENT]...

QEMU with its arguments boots the kernel with a disk whose id is `disk`; the script adds a QMP monitor. Once the machine has printed TEXT and the disk has then
done WRITES more writes, QEMU is told to quit. What the disk did is in the image then, and nothing after it. The serial output goes to LOG.
"""

import pathlib
import sys

# With -I Python does not look here by itself.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from machine import Machine  # noqa: E402


def written(machine: Machine) -> int:
    (disk,) = (drive for drive in machine.ask("query-blockstats") if drive.get("device") == "disk")
    return disk["stats"]["wr_operations"]


def main() -> None:
    text, writes, log, *command = sys.argv[1:]
    machine = Machine(command)
    try:
        machine.ready(text.encode())
        began = written(machine)
        while (done := written(machine) - began) < int(writes):
            if b"the initial process exited" in machine.seen:
                machine.fail(f"the program ended after {done} writes")
        machine.ask("quit")
        machine.qemu.wait(60)
    finally:
        machine.end(log)
    print(f"the machine was ended after {done} writes")


if __name__ == "__main__":
    main()
