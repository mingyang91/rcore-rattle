"""A machine that runs in QEMU, with its serial line and a QMP monitor. scripts/input.py, scripts/reads.py, scripts/screen.py, scripts/net.py, scripts/cut.py and scripts/crash.py use it."""

import json
import pathlib
import socket
import subprocess
import threading
import time
from typing import Any, NoReturn


class Machine:
    def __init__(self, arguments: list[str]) -> None:
        self.monitor, theirs = socket.socketpair()
        self.monitor.settimeout(60)
        with theirs:
            command = [*arguments, "-chardev", f"socket,id=qmp,fd={theirs.fileno()}", "-mon", "chardev=qmp,mode=control"]
            self.qemu = subprocess.Popen(
                command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, pass_fds=[theirs.fileno()]
            )
        self.answers = self.monitor.makefile()
        self.seen = bytearray()
        self.at = 0
        self.listener = threading.Thread(target=self.listen, daemon=True)
        self.listener.start()

    def listen(self) -> None:
        while piece := self.qemu.stdout.read1():
            self.seen.extend(piece)

    def fail(self, what: str) -> NoReturn:
        self.listener.join(1)
        raise SystemExit(f"{what}; the end of the output is {bytes(self.seen[-500:])!r}")

    def expect(self, text: bytes) -> bytes:
        """Waits for the text, and returns what came before it."""
        deadline = time.monotonic() + 60
        while (found := self.seen.find(text, self.at)) < 0:
            if time.monotonic() > deadline or self.qemu.poll() is not None:
                self.fail(f"the machine did not print {text!r}")
            time.sleep(0.01)
        before = bytes(self.seen[self.at : found])
        self.at = found + len(text)
        return before

    def type(self, text: str) -> None:
        try:
            self.qemu.stdin.write(text.encode())
            self.qemu.stdin.flush()
        except BrokenPipeError:
            self.fail(f"QEMU ended before {text!r} was typed")

    def ask(self, command: str, **arguments: Any) -> Any:
        """One QMP command, and what it returns. QEMU also sends events of its own, which are passed over."""
        try:
            self.monitor.sendall(json.dumps({"execute": command, "arguments": arguments}).encode() + b"\n")
            while line := self.answers.readline():
                answer = json.loads(line)
                if "error" in answer:
                    self.fail(f"QEMU refuses {command}: {answer['error']}")
                if "return" in answer:
                    return answer["return"]
        except OSError as error:
            self.fail(f"QEMU does not answer {command}: {error}")
        self.fail(f"QEMU ended before it answered {command}")

    def ready(self, text: bytes) -> None:
        """Waits until the program says that it has started. It is QEMU that greets first."""
        self.expect(text)
        self.answers.readline()
        self.ask("qmp_capabilities")

    def end(self, log: str) -> None:
        self.qemu.kill()
        self.qemu.wait()
        self.listener.join(1)
        pathlib.Path(log).write_bytes(self.seen)
