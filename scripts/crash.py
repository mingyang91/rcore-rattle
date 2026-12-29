#!/usr/bin/env python3
"""Cut the power at every write of the kernel's, and boot what is left.

Usage: python3 -I scripts/crash.py SUBSETS AGAIN IMAGE DIR QEMU [ARGUMENT]...

QEMU with its arguments boots a kernel whose initial process is tests/crash.rs, without a disk; the script adds the disk, which is a copy of IMAGE. The program
runs once, and QEMU's driver blklogwrites notes each write and each flush of the disk's. A power loss then leaves the disk with everything up to the last flush,
and any of the writes since. So after each write the script makes the disk that has all of them, and up to SUBSETS disks in all that have the last write and any others:
every such disk if there are no more, and otherwise a random choice that is the same each time. Of each disk
  - the script finishes the log, as a boot has to, and reads the files, also those without a name. They must be what they were before the call that wrote, or
    after it; or in the middle of a write to a file, a multiple of 8 KiB further; or at the end of a process, without some of the files that go with it;
  - the kernel boots. It must accept the disk and get to the program, and leave an empty log, and the same files but those without a name.
QEMU notes the writes of these boots too. The script draws the disks in a random order that is the same each time, until it has AGAIN of them to which the boot wrote,
because it finished a transaction or freed a file. There it cuts the power in the same way, after each write of the boot's. The boot after that must also leave an empty
log, and come to the same blocks as the one that nobody cut short. There is no third cut. The files of the script go to DIR. It says how each wrong disk was made, up to 20 of them, and then fails.
"""

import hashlib
import itertools
import multiprocessing
import os
import pathlib
import random
import struct
import sys
from concurrent.futures import ProcessPoolExecutor
from typing import Iterable, Iterator, NamedTuple

# With -I Python does not look here by itself.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from machine import Machine  # noqa: E402

BLOCK = 512
LOG = 64
PIECE = 8192
# Each file with its names, in order.
Files = list[tuple[tuple[str, ...], bytes]]
# A write of one block, or None for a flush.
Step = tuple[int, bytes] | None


class Unsound(Exception):
    pass


class Cut(NamedTuple):
    """The power goes when the disk has been given `given` steps, and `kept` are the writes since the last flush that it has."""

    given: int
    kept: tuple[int, ...]


class Boot(NamedTuple):
    """What came of the boot of one disk."""

    # Where the call stood when the power went.
    place: str
    wrong: list[str]
    steps: list[Step]
    # Of the blocks before the log, when the boot was over.
    digest: bytes


class Call(NamedTuple):
    what: str
    # The steps before it.
    first: int
    # What the files may be while it runs. The first is what they were before it.
    allowed: list[Files]


def logged(disk: bytes) -> dict[int, bytes]:
    """The transaction in the log: the blocks, and where they belong. No transaction is none."""
    head = len(disk) // BLOCK - LOG
    count, *homes = struct.unpack_from("<64Q", disk, head * BLOCK)
    if count >= LOG or any(home >= head for home in homes[:count]):
        return {}
    return {home: disk[(head + i) * BLOCK : (head + i + 1) * BLOCK] for i, home in enumerate(homes[:count], 1)}


def emptied(disk: bytes) -> bool:
    return not any(disk[-LOG * BLOCK :][:BLOCK])


def digest(disk: bytes) -> bytes:
    return hashlib.sha256(disk[: -LOG * BLOCK]).digest()


def patched(disk: bytes, writes: Iterable[tuple[int, bytes]]) -> bytes:
    new = bytearray(disk)
    for block, data in writes:
        new[block * BLOCK : (block + 1) * BLOCK] = data
    return bytes(new)


def files(disk: bytes) -> Files:
    """What an easy-fs image holds. Its blocks must be marked, each of them for one file, and no others."""
    _, _, inode_bitmap, inode_area, bitmap, area = struct.unpack_from("<6I", disk)
    inodes = 1 + inode_bitmap
    marks = inodes + inode_area
    data = range(marks + bitmap, marks + bitmap + area)
    used = []

    def block(b: int) -> bytes:
        if b not in data:
            raise Unsound(f"a file has block {b}, which is not for data")
        used.append(b)
        return disk[b * BLOCK : (b + 1) * BLOCK]

    def marked(start: int, blocks: int) -> list[int]:
        return [8 * i + bit for i, byte in enumerate(disk[start * BLOCK : (start + blocks) * BLOCK]) if byte for bit in range(8) if byte >> bit & 1]

    def content(k: int) -> bytes:
        size, *numbers, inner, outer = struct.unpack_from("<31I", disk, inodes * BLOCK + 128 * k)
        blocks = -(-size // BLOCK)
        lists = [inner] if blocks > 28 else []
        if blocks > 156:
            lists += struct.unpack("<128I", block(outer))[: -(-(blocks - 156) // 128)]
        for one in lists:
            numbers += struct.unpack("<128I", block(one))
        return b"".join(map(block, numbers[:blocks]))[:size]

    contents = {k: content(k) for k in marked(1, inode_bitmap)}
    if sorted(used) != [data[k] for k in marked(marks, bitmap)]:
        raise Unsound("the blocks that are marked are not those that the files have, each once")
    names: dict[int, list[str]] = {k: [] for k in contents if k}
    for raw, k in struct.iter_unpack("<28sI", contents[0]):
        if name := raw.split(b"\0")[0].decode("latin-1"):
            if k not in names:
                raise Unsound(f"{name} is a name of a file that is not there")
            names[k].append(name)
    if len(every := sum(names.values(), [])) != len(set(every)):
        raise Unsound("two files have one name")
    return sorted((tuple(sorted(names[k])), contents[k]) for k in names)


def named(all_files: Files) -> Files:
    return [file for file in all_files if file[0]]


class Model:
    """The files as the calls of tests/crash.rs should leave them. Descriptors and names lead to numbers of files."""

    def __init__(self, start: Files) -> None:
        self.contents = {k: content for k, (_, content) in enumerate(start)}
        self.names = {name: k for k, (names, _) in enumerate(start) for name in names}
        self.open: dict[str, int] = {}

    def files(self) -> Files:
        return sorted((tuple(sorted(n for n in self.names if self.names[n] == k)), content) for k, content in self.contents.items())

    def without(self, gone: tuple[int, ...]) -> Files:
        kept = {k: content for k, content in self.contents.items() if k not in gone}
        self.contents, whole = kept, self.contents
        left = self.files()
        self.contents = whole
        return left

    def call(self, what: str) -> list[Files]:
        """Makes a call, and returns what the files may be on the way: before it, in the middle, and after it."""
        states = [self.files()]
        match what.split():
            case ["open", fd, name]:
                self.open[fd] = self.names.setdefault(name, max(self.contents) + 1)
                self.contents[self.open[fd]] = b""
            case ["write", fd, *numbers]:
                at, length, seed = map(int, numbers)
                k = self.open[fd]
                old = self.contents[k]
                new = bytes((i // 512 * 7 + i * 3 + seed) & 255 for i in range(length))
                for size in range(max(len(old), PIECE), at, PIECE):
                    self.contents[k] = old.ljust(size, b"\0")
                    states.append(self.files())
                for done in [*range(0, length, PIECE), length]:
                    long = old.ljust(at, b"\0")
                    self.contents[k] = long[:at] + new[:done] + long[at + done :]
                    states.append(self.files())
            case ["link", old_name, name]:
                self.names[name] = self.names[old_name]
            case ["unlink", name]:
                del self.names[name]
            case ["close" | "exit" | "end", *fds]:
                for fd in fds:
                    del self.open[fd]
            case _:
                raise SystemExit(f"tests/crash.rs makes a call that nobody knows: {what}")
        gone = [k for k in self.contents if k not in self.names.values() and k not in self.open.values()]
        if what.startswith("exit"):
            states += [self.without(some) for n in range(len(gone)) for some in itertools.combinations(gone, n)]
        for k in gone:
            del self.contents[k]
        return [*states, self.files()]


def noted(log: pathlib.Path) -> list[Step]:
    """What blklogwrites has noted. Each entry has a block of its own: the sector, how many there are, and flags, of which 1 is a flush. The data follows."""
    data = log.read_bytes()
    steps: list[Step] = []
    at = BLOCK
    while at < len(data):
        sector, count, flags = struct.unpack_from("<3Q", data, at)
        if (count, flags) not in ((1, 0), (0, 1)):
            raise SystemExit(f"entry {len(steps)} of the log of writes is neither a write of one block nor a flush")
        steps.append(None if flags else (sector, data[at + BLOCK : at + 2 * BLOCK]))
        at += (1 + count) * BLOCK
    return steps


def with_notes(disk: pathlib.Path, log: pathlib.Path) -> list[str]:
    log.write_bytes(b"")
    # Nobody cuts the power of the computer that runs the test, so QEMU need not wait for its disk.
    parts = ",".join(f"{node}.driver=file,{node}.filename={path},{node}.cache.no-flush=on" for node, path in [("file", disk), ("log", log)])
    return ["-blockdev", f"driver=blklogwrites,node-name=disk,log-sector-size={BLOCK},{parts}"]


def flushed(steps: list[Step], given: int) -> int:
    """Up to which step a flush has made the first `given` ones last."""
    while given and steps[given - 1]:
        given -= 1
    return given


def cuts(steps: list[Step], first: int, last: int, subsets: int, choice: random.Random) -> Iterator[Cut]:
    """The power goes before any step after `first`, and then after each write up to `last`. After a flush the disk is the one with all writes before it."""
    for given in range(first, last + 1):
        if given > first and steps[given - 1] is None:
            continue
        fixed = () if given == first else (given - 1,)
        free = range(flushed(steps, given), given - len(fixed))
        every = 2 ** len(free)
        chosen = range(every) if every <= subsets else [every - 1, *choice.sample(range(every - 1), subsets - 1)]
        for bits in chosen:
            yield Cut(given, (*(w for i, w in enumerate(free) if bits >> i & 1), *fixed))


def cut_disk(disk: bytes, steps: list[Step], cut: Cut) -> bytes:
    return patched(disk, filter(None, [*steps[: flushed(steps, cut.given)], *(steps[w] for w in cut.kept)]))


def told(steps: list[Step], cut: Cut) -> str:
    return f"after step {cut.given} of {len(steps)}, with {list(cut.kept)} of the writes from {flushed(steps, cut.given)} on, which no flush has made last"


class Test:
    def __init__(self, subsets: int, image: pathlib.Path, work: pathlib.Path, command: list[str]) -> None:
        self.subsets, self.work, self.command = subsets, work, command
        self.disk = image.read_bytes()
        self.choice = random.Random(1)
        self.calls: list[Call] = []
        self.record()
        ends = [call.first for call in self.calls[1:]]
        self.jobs = [(call, cut) for call, end in zip(self.calls, ends) for cut in cuts(self.steps, call.first, end, subsets, self.choice)]
        self.jobs += [(self.calls[-1], cut) for cut in cuts(self.steps, len(self.steps), len(self.steps), subsets, self.choice)]
        self.order = self.choice.sample(range(len(self.jobs)), len(self.jobs))
        # The disks that are cut again, by their numbers.
        self.first: dict[int, Boot] = {}

    def record(self) -> None:
        disk, log = self.work / "crash.img", self.work / "crash-writes.log"
        disk.write_bytes(self.disk)
        machine = Machine([*self.command, *with_notes(disk, log)])
        model = Model(files(self.disk))
        try:
            while not self.calls or not self.calls[-1].what.startswith("end"):
                machine.expect(b"next: ")
                what = machine.expect(b"\r\n").decode()
                self.calls.append(Call(what, len(noted(log)), model.call(what)))
                machine.type(".")
            machine.expect(b"the initial process exited")
            machine.qemu.wait(60)
        finally:
            machine.end(str(self.work / "qemu-crash.log"))
        self.steps = noted(log)
        self.calls.append(Call("nothing more", len(self.steps), [model.files()]))
        if patched(self.disk, filter(None, self.steps)) != disk.read_bytes():
            raise SystemExit("the writes that QEMU noted do not make the disk that it left")

    def boot(self, disk: bytes) -> tuple[bytes, list[Step]]:
        """Boots a disk, and returns what it is when the program is about to make its first call, and the steps up to there."""
        path, log = (self.work / f"crash-{os.getpid()}.{end}" for end in ("img", "log"))
        path.write_bytes(disk)
        machine = Machine([*self.command, *with_notes(path, log)])
        try:
            machine.expect(b"next: ")
        finally:
            machine.end(str(self.work / f"crash-{os.getpid()}.out"))
        return path.read_bytes(), noted(log)

    def attempt(self, n: int) -> Boot:
        call, cut = self.jobs[n]
        disk = cut_disk(self.disk, self.steps, cut)
        wrong = []
        place = ""
        try:
            left = files(patched(disk, logged(disk).items()))
            if left == call.allowed[0]:
                place = "before"
            elif left in call.allowed and cut.given > call.first:
                place = "after" if left == call.allowed[-1] else f"midway in {call.what.split()[0]}"
            else:
                wrong.append("the files are neither those before the call nor those after it, nor any that it may leave on the way")
        except Unsound as why:
            wrong.append(f"the image is broken: {why}")
            left = None
        after, steps = b"", []
        try:
            after, steps = self.boot(disk)
            if not emptied(after):
                wrong.append("the boot left a log that is not empty")
            if left is not None and files(after) != named(left):
                wrong.append("the boot changed the files")
        except (SystemExit, Unsound) as why:
            wrong.append(failed(why))
        return Boot(place, wrong, steps, digest(after))

    def attempt_again(self, n: int, second: Cut) -> list[str]:
        """Cuts the first boot of a disk short, and returns what is wrong with the next."""
        first = self.first[n]
        wrong = []
        try:
            after, _ = self.boot(cut_disk(cut_disk(self.disk, self.steps, self.jobs[n][1]), first.steps, second))
            if not emptied(after):
                wrong.append("the next boot left a log that is not empty")
            if digest(after) != first.digest:
                wrong.append("the next boot leaves another disk than one that nobody cut short")
        except SystemExit as why:
            wrong.append(failed(why))
        return [f"the boot is cut short {told(first.steps, second)}: {what}" for what in wrong]


def failed(why: BaseException) -> str:
    # Only the end: the firmware says a lot before the kernel does.
    return f"the boot failed: {str(why)[-200:]}"


def attempt(n: int) -> Boot:
    return test.attempt(n)


def attempt_again(job: tuple[int, Cut]) -> list[str]:
    return test.attempt_again(*job)


def workers() -> ProcessPoolExecutor:
    """Each is a copy of this process as it is now, so it has the global `test`."""
    return ProcessPoolExecutor(len(os.sched_getaffinity(0)), multiprocessing.get_context("fork"))


def main() -> None:
    global test
    subsets, again, image, work, *command = sys.argv[1:]
    test = Test(int(subsets), pathlib.Path(image), pathlib.Path(work), command)
    places: list[str] = []
    problems: dict[int, list[str]] = {}
    drawn = wrote = 0
    with workers() as pool:
        for n, boot in zip(test.order, pool.map(attempt, test.order, chunksize=4)):
            places.append(boot.place)
            if boot.wrong:
                problems[n] = boot.wrong
            drawn += len(test.first) < int(again)
            if any(boot.steps):
                wrote += 1
                if len(test.first) < int(again):
                    test.first[n] = boot
    first_wrong = len(problems)
    seconds = [(n, cut) for n, boot in test.first.items() for cut in cuts(boot.steps, 0, len(boot.steps), test.subsets, random.Random(n)) if cut.given]
    second_wrong = 0
    with workers() as pool:
        for (n, _), wrong in zip(seconds, pool.map(attempt_again, seconds, chunksize=4)):
            second_wrong += bool(wrong)
            if wrong:
                problems.setdefault(n, []).extend(wrong)
    for n, wrong in sorted(problems.items())[:20]:
        call, cut = test.jobs[n]
        print("\n".join(f"{told(test.steps, cut)}, in `{call.what}`: {what}" for what in wrong))
    writes = sum(step is not None for step in test.steps)
    print(f"crash: {len(test.calls) - 1} calls made {writes} writes and {len(test.steps) - writes} flushes; {len(places)} disks, wrong at the first boot: {first_wrong}")
    print("crash: the files are those", ", ".join(f"{place} on {places.count(place)}" for place in sorted(set(filter(None, places)))), "disks")
    print(f"crash: the boot wrote to {wrote} of the disks; {drawn} were drawn to find {len(test.first)} of these, of {again} wanted, and their boots were cut short in "
          f"{len(seconds)} ways, wrong at the next boot: {second_wrong}")
    if problems:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
