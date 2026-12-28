#!/usr/bin/env python3
"""Send frames to a machine that runs tests/arp.rs, tests/datagrams.rs or tests/connections.rs, and check every byte of what it sends; answer the reference program udp;
or be the client of tests/server.rs and of the reference program tcp_simplehttp.

Usage: python3 -I scripts/net.py TEST LOG QEMU [ARGUMENT]...

TEST is `card`, `none` or `other` for tests/arp.rs: whether the machine has a network device, or in its slot a device that is none; `datagrams` or `connections` for
those programs; `echo` for udp; `server` for that program; or `http` for tcp_simplehttp, and then the first argument is its source file, which has the pages. QEMU with its arguments boots a kernel whose initial process is the program. The other end of the device's cable is a socket of this script, and
each datagram on it is a frame. The kernel answers frames in their order, and only requests for its address. So a request that is sent after a frame that must
have no answer also shows that the kernel took that frame and still works: its answer has to be the next frame that comes. For `echo` the device is on QEMU's
own network instead, and this script sends each datagram that comes to its port 26099 back; for `server` and `http` too, and a port of this host leads to port 80 of the
machine. The serial output goes to LOG.
"""

import pathlib
import random
import re
import socket
import struct
import sys
import tempfile
import time

# With -I Python does not look here by itself.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from machine import Machine  # noqa: E402

GUEST, HOST, ALL = bytes.fromhex("525400c0ffee"), bytes.fromhex("0200a1b2c3d4"), b"\xff" * 6
GROUP = bytes.fromhex("01005e000001")
GUEST_IP, HOST_IP = bytes([10, 0, 2, 15]), bytes([10, 0, 2, 2])
ARP, IPV4 = 0x0806, 0x0800


def ethernet(kind: int, body: bytes, to: bytes = GUEST, source: bytes = HOST) -> bytes:
    return to + source + struct.pack(">H", kind) + body


def arp(operation: int = 1, form: bytes = bytes([0, 1, 8, 0, 6, 4]), asked: bytes = GUEST_IP, mac: bytes = HOST, ip: bytes = HOST_IP) -> bytes:
    return form + struct.pack(">H", operation) + mac + ip + bytes(6) + asked


def answer(mac: bytes, ip: bytes) -> bytes:
    """What the kernel sends to the station that asked for its address."""
    return mac + GUEST + bytes([8, 6, 0, 1, 8, 0, 6, 4, 0, 2]) + GUEST + GUEST_IP + mac + ip


def checksum(data: bytes) -> int:
    total = sum(struct.unpack(f">{len(data) // 2 + len(data) % 2}H", data + bytes(len(data) % 2)))
    while total >> 16:
        total = (total & 0xFFFF) + (total >> 16)
    return total ^ 0xFFFF


def ip(protocol: int, body: bytes, total: int | None = None, first: int = 0x45, piece: int = 0, to: bytes = GUEST_IP, flip: int = 0, source: bytes = HOST_IP) -> bytes:
    """A packet. The checksum of its header is right, but for the bits in flip."""
    header = struct.pack(">BBHHHBBH", first, 0, 20 + len(body) if total is None else total, 7, piece, 64, protocol, 0) + source + to
    return header[:10] + struct.pack(">H", checksum(header) ^ flip) + header[12:] + body


def segment(protocol: int, body: bytes, at: int, flip: int = 0, source: bytes = HOST_IP) -> bytes:
    """The body with the checksum of UDP or TCP put in its place."""
    pseudo = source + GUEST_IP + struct.pack(">HH", protocol, len(body))
    return body[:at] + struct.pack(">H", checksum(pseudo + body) ^ flip) + body[at + 2 :]


def udp(data: bytes = b"hello", length: int | None = None, flip: int = 0, source: bytes = HOST_IP) -> bytes:
    return segment(17, struct.pack(">HHHH", 4000, 7, 8 + len(data) if length is None else length, 0) + data, 6, flip, source)


def datagram(data: bytes, mac: bytes = HOST, source: bytes = HOST_IP, sport: int = 4000, dport: int = 2001) -> bytes:
    """A frame for a socket of tests/datagrams.rs."""
    body = segment(17, struct.pack(">HHHH", sport, dport, 8 + len(data), 0) + data, 6, source=source)
    return ethernet(IPV4, ip(17, body, source=source), source=mac)


def sent(data: bytes, mac: bytes = HOST, to: bytes = HOST_IP, sport: int = 2001, dport: int = 4000) -> bytes:
    """What the kernel sends for a write to such a socket: with DF, since the identification is always 0 (RFC 6864). A checksum that comes out as 0 is sent as 65535:
    in UDP 0 says that there is none (RFC 768)."""
    body = struct.pack(">HHHH", sport, dport, 8 + len(data), 0) + data
    return from_kernel(17, body[:6] + struct.pack(">H", checksum_to(to, 17, body) or 0xFFFF) + data, mac, to)


def checksum_to(to: bytes, protocol: int, body: bytes) -> int:
    return checksum(GUEST_IP + to + struct.pack(">HH", protocol, len(body)) + body)


def from_kernel(protocol: int, body: bytes, mac: bytes, to: bytes) -> bytes:
    head = struct.pack(">BBHHHBBH", 0x45, 0, 20 + len(body), 0, 0x4000, 64, protocol, 0) + GUEST_IP + to
    return mac + GUEST + b"\x08\0" + head[:10] + struct.pack(">H", checksum(head) or 0xFFFF) + head[12:] + body


def tcp(data: bytes = b"hello", offset: int = 5, flip: int = 0) -> bytes:
    return segment(6, struct.pack(">HHIIBBHHH", 4000, 80, 1, 0, offset << 4, 2, 65535, 0, 0) + data, 16, flip)


def sent_from(source: bytes) -> bytes:
    return ethernet(IPV4, ip(17, udp(source=source), source=source))


# Frames that the kernel must take without an answer, and without harm.
SILENT = {
    "1 byte": b"\xff",
    "13 bytes": ethernet(ARP, b"")[:13],
    "14 bytes": ethernet(ARP, b""),
    "14 bytes of IPv4": ethernet(IPV4, b""),
    "33 bytes": ethernet(IPV4, ip(17, b""))[:33],
    "41 bytes": ethernet(ARP, arp())[:41],
    "a request to another station": ethernet(ARP, arp(), HOST),
    "a request for another address": ethernet(ARP, arp(asked=HOST_IP), ALL),
    "an answer to a request": ethernet(ARP, arp(2)),
    "a request whose frame is from a group": ethernet(ARP, arp(), source=GROUP),
    "a request whose frame is from all stations": ethernet(ARP, arp(), source=ALL),
    "a request of a group": ethernet(ARP, arp(mac=GROUP)),
    "a request of all stations": ethernet(ARP, arp(mac=ALL)),
    "ARP for another kind of network": ethernet(ARP, arp(form=bytes([0, 6, 8, 0, 6, 4]))),
    "ARP for another protocol": ethernet(ARP, arp(form=bytes([0, 1, 0x86, 0xDD, 6, 4]))),
    "ARP with longer station addresses": ethernet(ARP, arp(form=bytes([0, 1, 8, 0, 8, 4]))),
    "ARP with longer protocol addresses": ethernet(ARP, arp(form=bytes([0, 1, 8, 0, 6, 16]))),
    "another kind of frame": ethernet(0x86DD, arp()),
    "a header with options": ethernet(IPV4, ip(17, udp(), first=0x46)),
    "version 6": ethernet(IPV4, ip(17, udp(), first=0x65)),
    "a total length past the frame": ethernet(IPV4, ip(17, udp(), total=34)),
    "the longest total length": ethernet(IPV4, ip(17, udp(), total=65535)),
    "a total length of 19": ethernet(IPV4, ip(17, udp(), total=19)),
    "a total length of 0": ethernet(IPV4, ip(17, udp(), total=0)),
    "a header checksum that is off by one bit": ethernet(IPV4, ip(17, udp(), flip=1)),
    "the first fragment": ethernet(IPV4, ip(17, udp(), piece=0x2000)),
    "a later fragment": ethernet(IPV4, ip(17, udp(), piece=1)),
    "another address": ethernet(IPV4, ip(17, udp(), to=HOST_IP)),
    "UDP to all stations": ethernet(IPV4, ip(17, udp()), ALL),
    "a packet from address 0": sent_from(bytes(4)),
    "a packet from the address of all": sent_from(b"\xff" * 4),
    "a packet from the first address of a group": sent_from(bytes([224, 0, 0, 0])),
    "a packet from the last address of a group": sent_from(b"\xef\xff\xff\xff"),
    "a packet from our own address": sent_from(GUEST_IP),
    "ICMP": ethernet(IPV4, ip(1, bytes([8, 0, 0xF7, 0xFF, 0, 0, 0, 0]))),
    "UDP without a header": ethernet(IPV4, ip(17, b"")),
    "UDP of 7 bytes": ethernet(IPV4, ip(17, udp(length=7))),
    "UDP that is longer than its packet": ethernet(IPV4, ip(17, udp(length=14))),
    "the longest UDP length": ethernet(IPV4, ip(17, udp(length=65535))),
    "UDP with a checksum that is wrong": ethernet(IPV4, ip(17, udp(flip=1))),
    "UDP that is sound": ethernet(IPV4, ip(17, udp())),
    "UDP that is sound, with padding": ethernet(IPV4, ip(17, udp()) + bytes(9)),
    "as much UDP as a frame has": ethernet(IPV4, ip(17, udp(bytes(range(256)) * 5 + bytes(192)))),
    "TCP without a header": ethernet(IPV4, ip(6, b"")),
    "TCP that ends inside its header": ethernet(IPV4, ip(6, bytes(12))),
    "TCP with a header of 16 bytes": ethernet(IPV4, ip(6, tcp(offset=4))),
    "TCP with a header past its end": ethernet(IPV4, ip(6, tcp(offset=15))),
    "TCP with a checksum that is wrong": ethernet(IPV4, ip(6, tcp(flip=0x100))),
    "TCP that is sound": ethernet(IPV4, ip(6, tcp())),
    "1514 bytes of 255": b"\xff" * 1514,
    "2038 bytes of 255": b"\xff" * 2038,
    # The buffer has no room for these, and QEMU drops them.
    "2039 bytes": ethernet(ARP, arp(), ALL) + bytes(1997),
    "9000 bytes": ethernet(ARP, arp(), ALL) + bytes(8958),
}


class Wire(Machine):
    def __init__(self, arguments: list[str], socket_of_script: socket.socket, socket_of_card: str) -> None:
        self.cable, self.card, self.asked, self.first = socket_of_script, socket_of_card, 0, 0
        super().__init__(arguments)

    def send(self, frame: bytes) -> None:
        self.cable.sendto(frame, self.card)

    def comes(self, what: str, expected: bytes) -> None:
        try:
            got = self.cable.recv(65536)
        except TimeoutError:
            self.fail(f"{what}: no frame came")
        if got != expected:
            self.fail(f"{what}: expected {expected.hex()}, got {got.hex()}")

    def begins(self, name: str) -> None:
        """The program waits for a line, in this step."""
        self.expect(f"step {name}".encode())

    def goes(self, name: str) -> None:
        """The line, once the kernel has taken all frames before it."""
        self.request(name, 0)
        self.type("\n")

    def request(self, what: str, *padding: int) -> None:
        """Asks for the address of the kernel, once for each length of the padding, each time as another station, and only then looks for the answers."""
        stations = []
        for zeros in padding:
            self.asked += 1
            stations.append((b"\x02" + self.asked.to_bytes(5), b"\x0a" + (self.asked * 0x9E3779 % 2**24).to_bytes(3)))
            mac, address = stations[-1]
            self.send(ethernet(ARP, arp(mac=mac, ip=address), ALL if self.asked % 2 else GUEST) + bytes(zeros))
        for mac, address in stations:
            self.comes(what, answer(mac, address))

    def passes(self) -> None:
        """All frames of the test, whatever the program does meanwhile."""
        self.request("requests of many lengths", 0, 18, 1, 1472, 1996)
        # A probe, by a station that has no address yet and wants to know whether ours is taken (RFC 5227).
        self.send(ethernet(ARP, arp(ip=bytes(4)), ALL))
        self.comes("a probe", answer(HOST, bytes(4)))
        for what, frame in SILENT.items():
            self.send(frame)
            self.request(what, 0)
        # More than the device has buffers: those that find none wait in the socket.
        for frame in SILENT.values():
            self.send(frame)
        self.request("requests after many frames that have no answer", *[0] * 60)


def plugged(machine: Wire) -> None:
    machine.passes()
    for order, says in ("compute\n", b"computing"), ("sleep\n", b"sleeping"):
        machine.type(order)
        machine.expect(says)
        machine.passes()
    # The 16 bits of the rings' indices start again from 0 while the program computes.
    machine.type("compute\n")
    machine.expect(b"computing")
    for i in range(65536 // 64):
        machine.request(f"round {i} of many requests", *[0] * 64)
    machine.cable.settimeout(0.5)
    try:
        machine.fail(f"a frame came that nobody asked for: {machine.cable.recv(65536).hex()}")
    except TimeoutError:
        pass


def datagrams(machine: Wire) -> None:
    """The steps of tests/datagrams.rs."""

    def step(name: str, *frames: bytes) -> None:
        machine.begins(name)
        for frame in frames:
            machine.send(frame)
        machine.goes(name)

    far_host, second = bytes([10, 0, 2, 3]), bytes.fromhex("0200a1b2c3d5")
    machine.comes("a write before anything came", sent(b"to all", ALL))
    step(
        "matching",
        datagram(b"first"),
        datagram(b"no such port", dport=2003),
        datagram(b"other host", source=far_host),
        datagram(b"no such host", source=bytes([10, 0, 3, 2])),
        datagram(b"other far port", sport=4001),
        datagram(b"no such far port", sport=4002),
        datagram(b"second"),
        datagram(b"the ports the other way", sport=2001, dport=4000),
        datagram(b"other port", dport=2002),
        datagram(b"no such pair", sport=4001, dport=2002),
        datagram(b"third", second),
    )
    machine.comes("a write to the last station", sent(b"to the last station", second))
    machine.comes("a write to the other host", sent(b"to the other host", to=far_host))

    pattern = bytes(i * 7 % 251 for i in range(1472))
    step("lengths", datagram(b"long enough"), datagram(b""), datagram(b"none of this"), datagram(b"kept"), datagram(pattern))
    machine.comes("a write of no bytes", sent(b""))
    machine.comes("the longest write", sent(pattern))
    machine.expect(b"echo")
    source = random.Random(9)
    # Two bytes for which the checksum comes out as 0.
    zero = next(data for data in (n.to_bytes(2) for n in range(65536)) if sent(data)[40:42] == b"\xff\xff")
    for data in [zero, b"\0", b"\xff" * 1471, bytes(1472), *(source.randbytes(n) for n in [1, 2, 3, 7, 8, 511, 512, 513, 1470, 1471, 1472])]:
        machine.send(datagram(data))
        machine.comes(f"{len(data)} bytes back", sent(data))
    machine.send(datagram(b""))

    step("eight", *(datagram(b"%d" % i) for i in range(10)))
    step("after eight", datagram(b"room again"))
    step("bytes", *(datagram(bytes([first]) * n) for first, n in zip(b"abcde", [1400, 1400, 1297, 1296, 1])))
    step("after bytes", datagram(b"end"))
    step("left", datagram(b"nobody reads this"), datagram(b"nor this"))
    step("closed", datagram(b"for a socket that is closed"))
    step("again", datagram(b"new"))

    machine.expect(b"computing")
    time.sleep(0.2)
    machine.send(datagram(b"four"))
    machine.expect(b"all wait")
    # Long enough for the kernel to look for a thread that can run, again and again.
    time.sleep(0.5)
    machine.send(datagram(b"at last"))
    machine.expect(b"once more")
    time.sleep(0.2)
    machine.send(datagram(b""))
    machine.expect(b"signalled")
    machine.send(datagram(b"after the signal"))

    machine.expect(b"two processes")
    machine.request("while two processes wait", 0)
    machine.send(datagram(b"for the child", dport=2002))
    machine.send(datagram(b"for whoever reads first"))
    machine.comes("a write by the child", sent(b"from the child"))
    machine.expect(b"one process")
    machine.send(datagram(b"for the parent"))
    machine.send(datagram(b"the same numbers", dport=2002))
    machine.comes("a write by the parent", sent(b"from the parent"))
    # Nothing has come behind the last frame that should. The program waits for a line before it ends.
    step("end")
    machine.expect(b"the sockets are as they should be")


FIN, SYN, RST, PSH, ACK = 1, 2, 4, 8, 16
SIZE, ROOM = 1460, 4096


class Peer:
    """The other end of one connection. It knows what the kernel must have taken, and so every byte of what it must send, but for its first number."""

    def __init__(self, machine: Wire, port: int, first: int = 1000, dport: int = 80, mac: bytes = HOST, host: bytes = HOST_IP) -> None:
        self.machine, self.port, self.dport, self.mac, self.host = machine, port, dport, mac, host
        self.next, self.theirs, self.room = first, 0, ROOM

    def frame(self, data: bytes = b"", flags: int = ACK, ahead: int = 0, ack: int = 0, flip: int = 0, options: bytes = b"") -> bytes:
        """A segment that starts so many bytes past the next one, and acknowledges so many past what came."""
        numbers = (self.next + ahead) % 2**32, (self.theirs + ack) % 2**32
        head = struct.pack(">HHIIBBHHH", self.port, self.dport, *numbers, 5 + len(options) // 4 << 4, flags, 65535, 0, 0)
        body = segment(6, head + options + data, 16, flip, self.host)
        return ethernet(IPV4, ip(6, body, source=self.host), source=self.mac)

    def send(self, *what: bytes | int, **how: bytes | int) -> None:
        self.machine.send(self.frame(*what, **how))

    def comes(self, what: str, flags: int = ACK, data: bytes = b"") -> None:
        head = struct.pack(">HHIIBBHHH", self.dport, self.port, self.theirs, self.next, 0x50, flags, self.room, 0, 0)
        check = struct.pack(">H", checksum_to(self.host, 6, head + data))
        self.machine.comes(f"port {self.port}, {what}", from_kernel(6, head[:16] + check + head[18:] + data, self.mac, self.host))
        self.theirs = (self.theirs + len(data) + (flags & FIN)) % 2**32

    def asks(self) -> None:
        self.send(flags=SYN, options=bytes([2, 4, 5, 180]))

    def opens(self) -> None:
        """The answer to the SYN. The kernel chooses its first number, and that is taken from the frame."""
        frame = self.machine.cable.recv(65536, socket.MSG_PEEK)
        self.theirs, self.next = int.from_bytes(frame[38:42]), (self.next + 1) % 2**32
        # It goes up with the time (RFC 9293, 3.4.1).
        if not 0 < (self.theirs - self.machine.first) % 2**32 < 2**31:
            self.machine.fail(f"port {self.port}: the first number is {self.theirs}, after {self.machine.first}")
        self.machine.first = self.theirs
        self.comes("the answer to the SYN", SYN | ACK)
        self.theirs = (self.theirs + 1) % 2**32
        self.send()

    def gives(self, data: bytes, flags: int = ACK | PSH, ack: int = 0, options: bytes = b"") -> None:
        """The next bytes of the stream, or its end, which the kernel takes and acknowledges."""
        self.send(data, flags, ack=ack, options=options)
        self.next, self.room = (self.next + len(data) + (flags & FIN)) % 2**32, self.room - len(data)
        self.comes(f"the answer to {data[:20]!r}")

    def gets(self, data: bytes) -> None:
        """What one write of the program sends."""
        self.room = ROOM
        for at in range(0, len(data), SIZE):
            self.comes(f"byte {at} of {len(data)}", ACK | PSH, data[at : at + SIZE])

    def ends(self) -> None:
        """The program has read all, and closes the connection."""
        self.room = ROOM
        self.comes("the end", ACK | FIN)


def connections(machine: Wire) -> None:
    """The steps of tests/connections.rs."""

    def opened(port: int, first: int = 1000) -> Peer:
        peer = Peer(machine, port, first)
        peer.asks()
        peer.opens()
        return peer

    pattern = bytes(i * 7 % 251 for i in range(5000))
    machine.begins("listening")
    for flags in SYN | ACK, ACK, RST, FIN, SYN | FIN, 0:
        Peer(machine, 4999).send(b"no SYN", flags)
    Peer(machine, 4999).send(flags=SYN, flip=1)
    Peer(machine, 4999, dport=82).asks()
    peer = Peer(machine, 5000)
    peer.asks()
    machine.goes("a SYN before accept")
    peer.opens()
    machine.begins("accepted")
    peer.gives(b"hello")
    machine.goes("one segment")
    peer.ends()
    machine.begins("closed")
    peer.send(b"nobody has this")
    peer.send(flags=ACK | FIN)
    machine.goes("segments after close")

    peer = opened(5001)
    machine.begins("stream")
    peer.gives(b"abc")
    peer.send(b"abc", ahead=-3)
    peer.comes("bytes that came before")
    peer.send(b"cdef", ahead=-1)
    peer.comes("bytes of which one came before")
    peer.send(b"ghi", ahead=3)
    peer.comes("bytes too early")
    peer.send(b"def", flip=1)
    peer.send(b"def", flags=PSH)
    machine.request("a wrong checksum, and no ACK", 0)
    elsewhere = Peer(machine, 5001, peer.next, 82)
    elsewhere.theirs = peer.theirs
    elsewhere.send(b"def")
    machine.request("a segment for another port", 0)
    peer.send(b"def", ack=1)
    peer.comes("an ACK of what was not sent")
    for flags in SYN, SYN | ACK:
        peer.send(flags=flags)
        peer.comes("a SYN in the middle")
    peer.send(flags=RST, ahead=1)
    peer.comes("a reset with a number in the window")
    peer.send(flags=RST, ahead=ROOM)
    peer.send(flags=RST, ahead=-1)
    peer.send()
    machine.request("resets outside of the window, and an ACK alone", 0)
    peer.gives(b"def", ack=-1)
    peer.gives(b"ghi", options=b"\1\1\1\0")
    machine.goes("a stream")
    peer.room = ROOM
    machine.begins("pieces")
    peer.gives(b"0123456789")
    machine.goes("one segment for two reads")
    peer.ends()

    # The numbers start again from 0 in the first segment.
    peer = opened(5002, 2**32 - 100)
    machine.begins("full")
    peer.send(flags=RST, ahead=200)
    peer.comes("a reset with a number in the window, past the largest")
    for at in 0, 1460, 2920:
        peer.gives(pattern[at : min(at + SIZE, ROOM)])
    peer.send(pattern[ROOM : ROOM + 1])
    peer.comes("a byte that has no room")
    machine.goes("4096 bytes")
    machine.begins("room again")
    peer.room = 100
    peer.send(pattern[ROOM : ROOM + 101])
    peer.comes("a byte too many")
    peer.gives(pattern[ROOM : ROOM + 100])
    machine.goes("100 bytes more")
    peer.ends()

    peer = opened(5003)
    for size in 0, 1, 1460, 1461, 2920, 5000:
        peer.gets(pattern[:size])
    machine.begins("written")
    peer.send()
    machine.goes("an ACK of all")
    peer.ends()

    one, other = Peer(machine, 5004), Peer(machine, 5005, 7)
    far = Peer(machine, 5004, 2**31, mac=bytes.fromhex("0200a1b2c3d5"), host=bytes([10, 0, 2, 3]))
    for peer in one, other, far:
        peer.asks()
    for peer in one, other, far:
        peer.opens()
    machine.begins("three")
    for peer, data in (one, b"the "), (other, b"the "), (far, b"another "), (one, b"one"), (other, b"other"), (far, b"host"):
        peer.gives(data)
    machine.goes("three streams")
    for peer, data in (far, b"3"), (one, b"1"), (other, b"2"):
        peer.gets(data)
    for peer in other, one, far:
        peer.ends()

    machine.expect(b"waits for a connection")
    time.sleep(0.2)
    peer = opened(5006)
    machine.expect(b"waits for bytes")
    time.sleep(0.2)
    peer.gives(b"bytes")
    machine.expect(b"waits for the end")
    time.sleep(0.2)
    peer.room = ROOM
    peer.gives(b"", ACK | FIN)
    peer.gets(b"still here")
    machine.begins("half closed")
    peer.send(b"after the end")
    machine.request("bytes after the end", 0)
    peer.send(flags=ACK | FIN, ahead=-1)
    peer.comes("the end again")
    machine.goes("half closed")
    peer.ends()
    peer = opened(5007)
    machine.begins("bytes and the end")
    peer.gives(b"last", ACK | FIN)
    machine.goes("bytes and the end")
    peer.ends()
    machine.expect(b"all wait")
    # Long enough for the kernel to look for a thread that can run, again and again.
    time.sleep(0.5)
    peer = opened(5008)
    peer.gives(b"at last")
    peer.ends()

    peer = opened(5009)
    machine.expect(b"waits for a reset")
    peer.send(flags=RST)
    machine.begins("broken")
    peer.send(b"too late")
    Peer(machine, 5009, 5).asks()
    machine.goes("segments for a broken connection")
    machine.begins("closed again")
    peer = Peer(machine, 5009, 9)
    peer.asks()
    machine.goes("a connection between the same ports")
    peer.opens()
    machine.begins("bytes and a reset")
    peer.gives(b"rest")
    peer.send(flags=RST | ACK)
    machine.goes("bytes and a reset")
    opened(5010).ends()

    machine.begins("five")
    peers = [Peer(machine, 6000 + i, 100 * i) for i in range(5)]
    for peer in peers[0], peers[1], peers[0], Peer(machine, 6000, 77), *peers[2:]:
        peer.asks()
    machine.goes("more SYNs than a listener keeps")
    for peer in peers[:4]:
        peer.opens()
    machine.expect(b"waits for the fifth")
    peers[4].asks()
    peers[4].opens()
    machine.begins("five accepted")
    for i in 3, 0, 4, 2, 1:
        peers[i].gives(b"%d" % i)
    machine.goes("five streams")
    for peer in peers:
        peer.ends()
    machine.begins("nobody accepts")
    Peer(machine, 6005, dport=81).asks()
    machine.goes("a SYN that nobody accepts")
    machine.expect(b"listens again")
    peer = Peer(machine, 6006, dport=81)
    peer.asks()
    peer.opens()
    peer.ends()

    machine.begins("no room")
    peer = Peer(machine, 6007)
    peer.asks()
    machine.goes("a SYN for which there is no room")
    peer.opens()
    peer.ends()

    peer = opened(6008)
    peer.gets(b"from the child")
    machine.begins("one process")
    machine.goes("one of two processes has ended")
    peer.gets(b"from the parent")
    peer.ends()
    machine.begins("nobody")
    machine.goes("both have closed it")
    peers = [opened(6009), opened(6010)]
    for peer in peers:
        peer.ends()

    peer = opened(6011)
    machine.begins("checksum")
    # Two segments that differ in the 2 bytes of the checksum of TCP, and nowhere else.
    wrong, right = (peer.frame(b"checked", ACK | PSH, flip=flip) for flip in (1, 0))
    if [i for i, (a, b) in enumerate(zip(wrong, right, strict=True)) if a != b] != [51]:
        machine.fail("the two segments differ elsewhere")
    machine.send(wrong)
    machine.request("a segment with a wrong checksum", 0)
    machine.send(right)
    peer.next, peer.room = peer.next + 7, ROOM - 7
    peer.comes("the answer to the same segment with the right checksum")
    machine.goes("one of two segments")
    machine.begins("the child has it")
    machine.goes("the parent has closed it")
    peer.ends()
    machine.begins("killed")
    machine.goes("a signal has ended the last process that had it")
    peer.send()
    machine.begins("end")
    machine.goes("nothing more")
    machine.expect(b"the connections are as they should be")


def client(card: str, log: str, command: list[str]) -> None:
    """A client on this host, by the way of QEMU's own network."""
    if card == "http":
        closed, page = re.findall(r'let content = r#"(.*?)"#;', pathlib.Path(command[0]).read_text(), re.DOTALL)
        command = command[1:]
    with socket.create_server(("127.0.0.1", 0)) as free:
        port = free.getsockname()[1]
    forward = f"user,id=net,hostfwd=tcp:127.0.0.1:{port}-:80"
    machine = Machine([*command, "-netdev", forward, "-device", "virtio-net-device,netdev=net,bus=virtio-mmio-bus.3"])

    def fetch(path: str, expected: str) -> None:
        with socket.create_connection(("127.0.0.1", port), 60) as connection:
            connection.sendall(f"GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n".encode())
            answer = connection.makefile("rb")
            status = answer.readline()
            fields = dict(line.rstrip().split(b": ") for line in iter(answer.readline, b"\r\n"))
            body = answer.read(int(fields[b"Content-Length"]))
        if not status.startswith(b"HTTP/1.1 200 ") or body != expected.encode():
            machine.fail(f"{path}: {status!r} {body!r}")

    try:
        if card == "server":
            machine.expect(b"listening")
            request = random.Random(80).randbytes(6000)
            with socket.create_connection(("127.0.0.1", port), 60) as connection:
                connection.sendall(request)
                connection.shutdown(socket.SHUT_WR)
                answer = connection.makefile("rb").read()
            if answer != request[::-1]:
                machine.fail(f"{len(answer)} bytes came back, which are not the request backwards")
            machine.expect(b"served 6000 bytes")
        else:
            machine.expect(b"This is a very simple http server")
            for path, expected in ("/", page), ("/index.html", page), ("/close", closed):
                fetch(path, expected)
            machine.expect(b"finish tcp test")
        machine.expect(b"the initial process exited")
        machine.qemu.wait(60)
    finally:
        machine.end(log)
    if b"anicked" in machine.seen:
        machine.fail("something panicked")
    print("the server answered its client" if card == "server" else "the reference server sent its pages")


def echo(log: str, command: list[str]) -> None:
    """udp sends a line to port 26099 of 10.0.2.2, which is this host, and prints what comes back."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as port:
        port.bind(("127.0.0.1", 26099))
        port.settimeout(60)
        machine = Machine([*command, "-netdev", "user,id=net", "-device", "virtio-net-device,netdev=net,bus=virtio-mmio-bus.3"])
        try:
            machine.expect(b"waiting for reply")
            try:
                data, sender = port.recvfrom(65536)
            except TimeoutError:
                machine.fail("no datagram came")
            if data != b"Hello rCoreOS user program!":
                machine.fail(f"udp sent {data!r}")
            port.sendto(b"the reply to " + data, sender)
            machine.expect(b"receive reply <the reply to Hello rCoreOS user program!>")
            machine.expect(b"the initial process exited")
            machine.qemu.wait(60)
        finally:
            machine.end(log)
        if b"anicked" in machine.seen:
            machine.fail("something panicked")
    print("the reference program got its reply")


STEPS = {"datagrams": datagrams, "connections": connections}


def main() -> None:
    card, log, command = sys.argv[1], sys.argv[2], sys.argv[3:]
    if card == "echo":
        echo(log, command)
        return
    if card in ("server", "http"):
        client(card, log, command)
        return
    with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as cable:
        ours, theirs = f"{directory}/script", f"{directory}/card"
        cable.bind(ours)
        cable.settimeout(20)
        slot = "bus=virtio-mmio-bus.3"
        plug = ["-netdev", f"dgram,id=net,local.type=unix,local.path={theirs},remote.type=unix,remote.path={ours}",
                "-device", f"virtio-net-device,netdev=net,mac={GUEST.hex(':')},{slot}"]  # fmt: skip
        devices = {"card": plug, "datagrams": plug, "connections": plug, "none": [], "other": ["-device", f"virtio-rng-device,{slot}"]}
        machine = Wire(command + devices[card], cable, theirs)
        try:
            if card in STEPS:
                STEPS[card](machine)
            else:
                machine.expect(b"ready for frames")
                if card == "card":
                    plugged(machine)
                else:
                    machine.type("compute\n")
                    machine.expect(b"computing")
                    machine.type("sleep\n")
                    machine.expect(b"sleeping")
                machine.type("end\n")
            machine.expect(b"the initial process exited")
            machine.qemu.wait(60)
        finally:
            machine.end(log)
        if b"anicked" in machine.seen:
            machine.fail("something panicked")
    says = {
        "card": "the kernel answered what it should",
        "datagrams": "the datagrams went where they should",
        "connections": "the connections carried what they should",
    }
    print(says.get(card, f"the kernel ran as it should without a network device ({card})"))


if __name__ == "__main__":
    main()
