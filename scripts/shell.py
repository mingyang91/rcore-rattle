#!/usr/bin/env python3
"""Type commands into the user shell, or what a test asks for, and check what comes back.

Usage: python3 -I scripts/shell.py SESSION LOG QEMU [ARGUMENT]...

QEMU with its arguments boots a kernel that runs a shell, on a disk that has filea as scripts/run-qemu.sh makes it. For the session `files` that is the shell of
ch7, which ch7b_initproc starts. For `pipes` it is that of ch8, which is the initial process and shows its prompt only at the end of the next line. The shell
never exits, so the script stops QEMU once it has seen everything. For `keys` tests/keys.rs is the initial process, which says what it wants typed, and the script waits
a while before it types, so that the program does first what it does without. The serial output goes to LOG.
"""

import pathlib
import subprocess
import sys
import threading
import time
from typing import NoReturn

PROMPT = b">> "
HELLO = b"Hello, world from user mode program!"
# What tests/descriptors.rs writes to descriptors that are closed or for reading.
NEVER = b"this line must not appear"
# What is in filea.
NUMBERS = "".join(f"[{i:04}]" for i in range(200)).encode()
# For each shell, what is typed at a prompt, and what must come before the prompts that answer it, in this order.
FILES = [
    (b"", []),
    (b"\n", []),
    (b"ch5b_exit\n", [b"exited with code 0"]),
    # 127 takes back the letter before it.
    (b"ch2b_hello_worlx\x7fd\n", [HELLO, b"exited with code 0"]),
    (b"no_such_program\n", [b"Error when executing!", b"exited with code -4"]),
    # tests/descriptors.rs: standard output is closed, and what dup made of it goes on.
    (b"descriptors\n", [b"descriptor 3 still prints", b"the child has descriptor 3", b"the parent kept it", HELLO,
                        b"the descriptors are as they should be", b"exited with code 0"]),
    (b"ch6b_cat\n", [NUMBERS, b"exited with code 0"]),
    # Programs with arguments. Two spaces in a row make an empty one.
    (b"ch7b_cat filea\n", [NUMBERS, b"exited with code 0"]),
    (b"cmdline_args one  three\n", [b"argc = 4", b"argv[0] = cmdline_args\r\n", b"argv[1] = one\r\n", b"argv[2] = \r\n", b"argv[3] = three\r\n",
                                    b"exited with code 0"]),
    (b"cmdline_args\n", [b"argc = 1", b"argv[0] = cmdline_args\r\n", b"exited with code 0"]),
    # tests/files.rs: what openat, read, dup, fork and close do to files of the disk.
    (b"files\n", [b"the files are as they should be", b"exited with code 0"]),
    # The reference tests of openat and write; the second writes over filea.
    (b"ch6_file0\n", [b"Test file0 OK", b"exited with code 0"]),
    (b"ch6b_filetest_simple\n", [b"file_test passed", b"exited with code 0"]),
    (b"ch7b_cat filea\n", [b"Hello, world!", b"exited with code 0"]),
    # The shell puts the output of a program into a file.
    (b"cmdline_args to a file > said\n", [b"exited with code 0"]),
    (b"ch7b_cat said\n", [b"argc = 4", b"argv[3] = file\r\n", b"exited with code 0"]),
    # tests/until_timeout.rs, with a program that ends in time and one that never ends.
    (b"until_timeout ch2b_hello_world 5000\n", [HELLO, b"the child exited in time, exit code = 0", b"exited with code 0"]),
    (b"until_timeout infloop 300\n", [b"the child has run for 300ms, kill it!", b"the exit code of the child is -2", b"exited with code 0"]),
    # Typed at once, so most of it comes while the programs run. None of it may be lost.
    (b"ch3_sleep\n" + b"ch2b_hello_world\n" * 12, [b"exited with code 0"] + [HELLO, b"exited with code 0"] * 12),
]
LOUD = HELLO.upper()
COMMANDS = [
    (b"ch2b_hello_world", [HELLO]),
    (b"ch2b_hello_world | capitals", [LOUD]),
    (b"ch2b_hello_world | capitals | capitals", [LOUD]),
    # Input from a file, output to one, and both around a pipe.
    (b"capitals < filea", [NUMBERS]),
    (b"ch2b_hello_world | capitals > loud", []),
    (b"capitals < loud", [LOUD]),
    (b"capitals < filea | capitals | capitals > again", []),
    (b"capitals < again", [NUMBERS]),
    # Arguments for the programs of a pipeline.
    (b"ch7b_cat filea | capitals", [NUMBERS]),
    (b"cmdline_args one two | capitals | capitals > said", []),
    (b"ch7b_cat said | capitals", [b"ARGC = 3", b"ARGV[0] = CMDLINE_ARGS", b"ARGV[1] = ONE", b"ARGV[2] = TWO"]),
    # The first program is not there, so the next one reads what the shell's child says, and then the end.
    (b"no_such_program | capitals", [b"ERROR WHEN EXECUTING!"]),
    # The pipes of all of these are free again.
    *[(b"ch2b_hello_world | capitals", [LOUD])] * 20,
]
# The empty line after each command has the shell show the prompt that follows the answers.
PIPES = [(b"\n", []), *((command + b"\n\n", [command, *answers]) for command, answers in COMMANDS)]
# tests/keys.rs: a thousand bytes at once, which are more than the kernel keeps, and bytes for two processes that read at once.
ASKS = b": \r\n"
THOUSAND = "".join(f"{i:04}" for i in range(250)).encode()
KEYS = [
    (b"a", [ASKS]),
    (THOUSAND, [b"nobody read, and the program went on", ASKS]),
    (THOUSAND, [ASKS]),
    (bytes([0, *range(32, 231)]), [ASKS]),
    (b"y", [ASKS]),
    (b"z", [ASKS]),
    (b"x", [b"the console is heard as it should be", b"the initial process exited"]),
]


def shell(commands: list) -> tuple:
    return b"Rust user shell", 0, [(typed, [*answers, PROMPT]) for typed, answers in commands]


# What each session begins with, how long the script waits before it types, and what it types and must see then.
SESSIONS = {"files": shell(FILES), "pipes": shell(PIPES), "keys": (b"one letter" + ASKS, 0.5, KEYS)}


def main() -> None:
    qemu = subprocess.Popen(sys.argv[3:], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    seen = bytearray()

    def listen() -> None:
        while piece := qemu.stdout.read1():
            seen.extend(piece)

    listener = threading.Thread(target=listen, daemon=True)
    listener.start()
    at = 0

    def expect(text: bytes) -> None:
        nonlocal at
        deadline = time.monotonic() + 60
        while (found := seen.find(text, at)) < 0:
            if time.monotonic() > deadline or qemu.poll() is not None:
                fail(f"{text!r} did not come")
            time.sleep(0.01)
        at = found + len(text)

    def fail(what: str) -> NoReturn:
        listener.join(1)
        raise SystemExit(f"{what}; the end of its output is {bytes(seen[-500:])!r}")

    try:
        start, pause, steps = SESSIONS[sys.argv[1]]
        expect(start)
        for typed, answers in steps:
            time.sleep(pause)
            try:
                qemu.stdin.write(typed)
                qemu.stdin.flush()
            except BrokenPipeError:
                fail(f"QEMU ended before {typed!r} was typed")
            for answer in answers:
                expect(answer)
    finally:
        qemu.kill()
        qemu.wait()
        listener.join(1)
        pathlib.Path(sys.argv[2]).write_bytes(seen)
    if NEVER in seen:
        raise SystemExit(f"the output has {NEVER!r}")
    print("everything that was typed was answered")


if __name__ == "__main__":
    main()
