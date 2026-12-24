#!/usr/bin/env python3
"""Press keys and move the mouse of a machine that runs tests/input.rs, and check the events that the program gets.

Usage: python3 -I scripts/input.py DEVICES LOG QEMU [ARGUMENT]...

DEVICES is `both`, `keyboard`, `mouse` or `none`: which of the two devices the machine has; or `other`: it has the mouse, and in the slot of the keyboard a device
that is no keyboard. QEMU with its arguments boots a kernel whose initial process is the program;
the script adds the devices, in the slots where the kernel looks for them, and a QMP monitor. QEMU answers the QMP command input-send-event only after it has
put the events into the queue of the device, so the program is asked to look when they are there, and nothing here depends on how fast the machine is.
The serial output goes to LOG.
"""

import pathlib
import sys
from typing import Any

# With -I Python does not look here by itself.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from machine import Machine  # noqa: E402

# The devices of each machine, by their slots.
DEVICES = {
    "both": {4: "keyboard", 5: "mouse"},
    "keyboard": {4: "keyboard"},
    "mouse": {5: "mouse"},
    "none": {},
    "other": {4: "rng", 5: "mouse"},
}
# The names that QEMU has for some keys, and the codes that Linux has for them, which the device uses.
KEYS = {name: 30 + i for i, name in enumerate("asdfghjkl")} | {name: 16 + i for i, name in enumerate("qwertyuiop")}
BUFFERS = 64
TYPE_KEY, TYPE_MOVE = 1, 2
LEFT_BUTTON = 0x110
# What event_get returns for the event that ends a group (type, code and value 0), and if there is none.
ZERO = 0


def event(kind: int, code: int, value: int) -> int:
    return kind << 48 | code << 32 | value % 2**32


def key(name: str, down: bool) -> dict[str, Any]:
    return {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": name}}}


def move(axis: str, value: int) -> dict[str, Any]:
    return {"type": "rel", "data": {"axis": axis, "value": value}}


def button(down: bool) -> dict[str, Any]:
    return {"type": "btn", "data": {"down": down, "button": "left"}}


class Typist(Machine):
    def send(self, *events: dict[str, Any]) -> None:
        """One group of events for each device: QEMU ends it with an event that is all zeros."""
        self.ask("input-send-event", events=list(events))

    def order(self, line: str) -> bytes:
        self.type(line + "\n")
        return self.expect(b"looked\r\n")

    def look(self, what: str, *expected: int) -> None:
        """The program looks once for each of the events, and gets these."""
        printed = self.order(f"look {len(expected)}").split()
        got = [int(word, 16) for word in printed[1::2]]
        if got != list(expected):
            self.fail(f"{what}: expected {[f'{e:016x}' for e in expected]}, got {[f'{e:016x}' for e in got]}")

    def rest(self) -> None:
        """The program sleeps for some ticks of the timer, and calls getpid and key_pressed."""
        if not self.order("rest 50").endswith(b" byte 0\r\n"):
            self.fail("the program did not come back from its sleep, or a byte came that nobody typed")

    def ahead(self) -> None:
        """More commands are typed while the program sleeps, again and again until one of their bytes has come. The byte is then there to be read."""
        self.order("hold\nlook 1\nlook 1")

    def sum(self, what: str, times: int, events: int, total: int) -> None:
        """The program looks so many times, and gets so many events that are not 0, with this sum."""
        printed = self.order(f"sum {times}").split()
        if printed != [b"events", str(events).encode(), b"sum", f"{total % 2**64:016x}".encode()]:
            self.fail(f"{what}: expected {events} events with the sum {total % 2**64:016x}, got {b' '.join(printed)!r}")


def keyboard(machine: Typist) -> None:
    machine.send(key("a", True))
    machine.send(key("a", False))
    machine.look("a key that is pressed and let go", event(TYPE_KEY, 30, 1), ZERO, event(TYPE_KEY, 30, 0), ZERO, ZERO)

    # What waits in the queue is not touched by the timer, by a kernel that has nothing to run, or by another system call.
    machine.send(key("d", True))
    machine.rest()
    machine.look("a key from before the program slept", event(TYPE_KEY, KEYS["d"], 1), ZERO, ZERO)

    # Each byte of a command interrupts the hart. These come while a key waits in the queue, and event_get leaves those alone that wait to be read.
    machine.send(key("f", True))
    machine.ahead()
    machine.expect(f"event {event(TYPE_KEY, KEYS['f'], 1):016x}\r\nlooked\r\n".encode())
    machine.expect(f"event {ZERO:016x}\r\nlooked\r\n".encode())
    machine.look("a key and commands that were typed ahead", ZERO)

    names = list(KEYS)
    # Two groups are 4 events, so these go round the ring of 64 more than three times.
    for i in range(50):
        name = names[i % len(names)]
        machine.send(key(name, True))
        machine.send(key(name, False))
        machine.look(f"key {i} of 50", event(TYPE_KEY, KEYS[name], 1), ZERO, event(TYPE_KEY, KEYS[name], 0), ZERO)
    machine.look("after 50 keys", ZERO)

    # Nobody looks meanwhile. The first 32 groups fill the buffers, and the device drops the other 8.
    groups = [(names[i // 2 % len(names)], i % 2 == 0) for i in range(BUFFERS // 2 + 8)]
    for name, down in groups:
        machine.send(key(name, down))
    kept = [word for name, down in groups[: BUFFERS // 2] for word in (event(TYPE_KEY, KEYS[name], down), ZERO)]
    machine.look("as many events as there are buffers, and 16 more", *kept, ZERO, ZERO)
    machine.send(key("k", True))
    machine.look("a key after events were dropped", event(TYPE_KEY, KEYS["k"], 1), ZERO, ZERO)

    # More than 65536 events, so the 16 bits of the ring's index start again from 0. Each command fills all buffers.
    group = [key(names[i % len(names)], i % 3 == 0) for i in range(BUFFERS - 1)]
    total = sum(event(TYPE_KEY, KEYS[names[i % len(names)]], i % 3 == 0) for i in range(BUFFERS - 1))
    for i in range(65536 // BUFFERS + 2):
        machine.send(*group)
        machine.sum(f"round {i} of the ring", BUFFERS, BUFFERS - 1, total)
    machine.look("after many events", ZERO)


def mouse(machine: Typist) -> None:
    machine.send(move("y", 9))
    machine.rest()
    machine.look("a move from before the program slept", event(TYPE_MOVE, 1, 9), ZERO, ZERO)
    machine.send(move("x", 5), move("y", -7))
    machine.send(button(True))
    machine.look(
        "the mouse", event(TYPE_MOVE, 0, 5), event(TYPE_MOVE, 1, -7), ZERO, event(TYPE_KEY, LEFT_BUTTON, 1), ZERO, ZERO
    )
    for i in range(1, BUFFERS + 1):
        machine.send(move("x", i))
        machine.look(f"move {i} of the mouse", event(TYPE_MOVE, 0, i), ZERO)
    machine.look("after the mouse", ZERO)


def both(machine: Typist) -> None:
    """The mouse is looked at only when the keyboard has nothing."""
    machine.send(move("y", 3))
    machine.send(key("s", True))
    machine.look("the mouse, and then a key", event(TYPE_KEY, KEYS["s"], 1), ZERO, event(TYPE_MOVE, 1, 3), ZERO, ZERO)
    machine.send(move("x", 1))
    machine.look("the first event of the mouse", event(TYPE_MOVE, 0, 1))
    machine.send(key("s", False))
    machine.look("a key between two events of the mouse", event(TYPE_KEY, KEYS["s"], 0), ZERO, ZERO, ZERO)


def main() -> None:
    devices = DEVICES[sys.argv[1]]
    slots = [f"virtio-{device}-device,bus=virtio-mmio-bus.{slot}" for slot, device in devices.items()]
    machine = Typist(sys.argv[3:] + [word for slot in slots for word in ("-device", slot)])
    try:
        machine.ready(b"ready for events")
        machine.look("before any event", ZERO, ZERO)
        if "keyboard" in devices.values():
            keyboard(machine)
        if "mouse" in devices.values():
            mouse(machine)
        if devices == DEVICES["both"]:
            both(machine)
        machine.sum("at the end", 1000, 0, 0)
        machine.type("end\n")
        machine.expect(b"the initial process exited")
        machine.qemu.wait(60)
    finally:
        machine.end(sys.argv[2])
    print(f"the program got the events that it should ({sys.argv[1]})")


if __name__ == "__main__":
    main()
