#!/usr/bin/env python3
"""Have tests/screen.rs draw on the screen of a machine, and compare what the display shows with what it should, pixel by pixel.

Usage: python3 -I scripts/screen.py MACHINE WORKDIR LOG QEMU [ARGUMENT]...

MACHINE is `display`: it has a display, a keyboard and a mouse; `none`: it has none of them; `other`: in the slot of the display it has a device that is no
display; or `small`: the display has too little memory for the picture, and says so. QEMU with its arguments boots a kernel whose initial process is the program.
The display does what it is told before framebuffer_flush returns, and the program prints a line after that, so the picture is taken when it stands, and nothing
here depends on how fast the machine is. The frames of the screen hold garbage when the kernel starts. WORKDIR gets the garbage and one picture at a time. The
serial output goes to LOG.
"""

import pathlib
import struct
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from input import KEYS, TYPE_KEY, Machine, event, key  # noqa: E402

MACHINES = {
    "display": ({4: "keyboard", 5: "mouse", 6: "gpu"}, []),
    "none": ({}, []),
    "other": ({6: "rng"}, []),
    "small": ({6: "gpu"}, ["-global", "virtio-gpu-device.max_hostmem=1M"]),
}
WIDTH, HEIGHT = 1280, 800
SCREEN_BYTES = 1000 * 4096


def picture(n: int, x: int, y: int) -> int:
    """Pixel (x, y) of picture n, red in the bits 16 to 23, green below it and blue at the end. tests/screen.rs computes the same. Picture 0 is black."""
    if n == 0:
        return 0
    if 100 <= y < 700 and 2 * abs(x - WIDTH // 2) <= y - 100:
        return n * 0x314159 % 0x1000000
    return ((y * WIDTH + x) * 0x9E3779 + n * 0x123457) % 0x1000000


def pixels(upper: int, lower: int) -> bytes:
    """The upper half of one picture and the lower half of another, three bytes for each pixel."""
    return b"".join(
        picture(upper if y < HEIGHT // 2 else lower, x, y).to_bytes(3, "big") for y in range(HEIGHT) for x in range(WIDTH)
    )


def image_end(kernel: bytes) -> int:
    """Where the image of the kernel ends in memory."""
    (first,), (size, count) = struct.unpack_from("<Q", kernel, 32), struct.unpack_from("<HH", kernel, 54)
    segments = [struct.unpack_from("<IIQQQQQQ", kernel, first + size * i) for i in range(count)]
    return max(start + length for kind, _, _, _, start, _, length, _ in segments if kind == 1)


class Screen:
    def __init__(self, machine: Machine, file: pathlib.Path) -> None:
        self.machine = machine
        self.file = file

    def say(self, text: bytes, answer: bytes) -> bytes:
        self.machine.qemu.stdin.write(text)
        self.machine.qemu.stdin.flush()
        return self.machine.expect(answer + b"\r\n")

    def do(self, word: str) -> bytes:
        return self.say(word.encode() + b"\n", b"did it")

    def compare(self, what: str, upper: int, lower: int) -> None:
        self.machine.ask("screendump", filename=str(self.file))
        shown = self.file.read_bytes()
        self.file.unlink()
        head = b"P6\n%d %d\n255\n" % (WIDTH, HEIGHT)
        if not shown.startswith(head) or len(shown) != len(head) + 3 * WIDTH * HEIGHT:
            self.machine.fail(f"{what}: the picture is no {WIDTH} by {HEIGHT} pixels: {len(shown)} bytes that start with {shown[:20]!r}")
        shown, expected = shown[len(head) :], pixels(upper, lower)
        if shown == expected:
            return
        wrong = [i for i in range(WIDTH * HEIGHT) if shown[3 * i : 3 * i + 3] != expected[3 * i : 3 * i + 3]]
        i = wrong[0]
        self.machine.fail(
            f"{what}: {len(wrong)} pixels are wrong; the first is ({i % WIDTH}, {i // WIDTH}): "
            f"expected {expected[3 * i : 3 * i + 3].hex()}, got {shown[3 * i : 3 * i + 3].hex()}"
        )


def display(screen: Screen) -> None:
    screen.do("begin")
    screen.compare("before anything is drawn", 0, 0)
    screen.do("one")
    screen.compare("the first picture", 1, 1)
    screen.do("two")
    screen.compare("a picture that the display was not told to show", 1, 1)
    screen.machine.send(key("a", True))
    screen.do("flush")
    screen.compare("the same picture after framebuffer_flush", 2, 2)
    expected = f"event {event(TYPE_KEY, KEYS['a'], 1):016x}".encode()
    if (got := screen.do("event").strip()) != expected:
        screen.machine.fail(f"a key from before framebuffer_flush: expected {expected!r}, got {got!r}")
    screen.do("child")
    screen.compare("the upper half drawn by another process", 3, 2)
    screen.do("rest")
    screen.compare("the lower half drawn by the first process", 3, 3)
    for what in "refusals", "faults", "frames", "same":
        screen.do(what)
        screen.compare(f"after `{what}`", 3, 3)
    screen.say(b"bytes\n", b"type")
    screen.say(b"byte", b"typed")
    screen.compare("a picture that the display was not told to show, after bytes came", 3, 3)
    screen.machine.send(key("b", True))
    screen.machine.expect(b"did it\r\n")
    screen.compare("the same picture after framebuffer_flush, with bytes that nobody had read", 4, 4)


def main() -> None:
    devices, options = MACHINES[sys.argv[1]]
    work, log, arguments = pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]), sys.argv[4:]
    start = (image_end(pathlib.Path(arguments[arguments.index("-kernel") + 1]).read_bytes()) + 4095) // 4096 * 4096
    garbage = work / "screen-garbage"
    garbage.write_bytes(bytes(range(1, 252)) * (SCREEN_BYTES // 251 + 1))
    loader = ["-device", f"loader,file={garbage},addr={start:#x},force-raw=on"]
    machine = Machine([*arguments, *options, *loader], devices)
    try:
        machine.expect(b"ready to draw\r\n")
        # It is QEMU that greets first.
        machine.answers.readline()
        machine.ask("qmp_capabilities")
        screen = Screen(machine, work / "screen.ppm")
        if sys.argv[1] == "display":
            display(screen)
        else:
            screen.do("nothing")
        machine.qemu.stdin.write(b"end\n")
        machine.qemu.stdin.flush()
        machine.expect(b"the initial process exited")
        machine.qemu.wait(60)
    finally:
        machine.qemu.kill()
        machine.qemu.wait()
        machine.listener.join(1)
        log.write_bytes(machine.seen)
    print(f"the screen is as it should be ({sys.argv[1]})")


if __name__ == "__main__":
    main()
