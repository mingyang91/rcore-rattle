//! Runs the erased kernel/src/net.rt and what it uses on the host, against a network device that does what QEMU's never does: it says that a frame is shorter than
//! the device's own header or longer than its buffer, and it always has another frame for a buffer. Then the numbers
//! that a test on QEMU meets only by chance: our own that start again, and a checksum of 0. And the capacity of a disk that changes while the kernel reads it.
//! scripts/rt2rs-check.sh compiles and runs it.

#![allow(dead_code)]

#[path = "../../target/gen/kernel/bus.rs"]
mod bus;
#[path = "../../target/gen/kernel/config.rs"]
mod config;
#[path = "../../target/gen/kernel/files.rs"]
mod files;
#[path = "../../target/gen/kernel/net.rs"]
mod net;
#[path = "../../target/gen/kernel/packet.rs"]
mod packet;
#[path = "../../target/gen/kernel/pipe.rs"]
mod pipe;
#[path = "../../target/gen/kernel/socket.rs"]
mod socket;

/// The part of kernel/src/hal.rt that they use. A device here has only the methods that are called.
mod hal {
    pub trait Hal {
        fn read_u8(&self, _: u64) -> u8 { unreachable!() }
        fn shared_base(&self, _: u64) -> u64 { unreachable!() }
        fn fence(&mut self);
        fn shared_read(&mut self, _: u64, _: u64) -> u64 { unreachable!() }
        fn shared_write(&mut self, _: u64, _: u64, _: u64) { unreachable!() }
        fn ring_write16(&mut self, _: u64, _: u64, _: u16) { unreachable!() }
        fn ring_read16(&mut self, _: u64, _: u64) -> u16 { unreachable!() }
        fn ring_read32(&mut self, _: u64, _: u64) -> u32 { unreachable!() }
        fn register(&mut self, _: u64, _: u64) -> u32 { unreachable!() }
        fn set_register(&mut self, _: u64, _: u64, _: u32) { unreachable!() }
        fn config_byte(&mut self, _: u64, _: u64) -> u8 { unreachable!() }
        fn disk_size(&mut self, _: u64) -> u32 { unreachable!() }
        fn plic(&mut self, _: u64) -> u32 { unreachable!() }
        fn set_plic(&mut self, _: u64, _: u32) { unreachable!() }
        fn set_uart_interrupts(&mut self, _: u8) { unreachable!() }
        fn time(&mut self) -> u64 { unreachable!() }
    }
}

mod page_table {
    pub const PERM_R: u64 = 1;
    pub const PERM_W: u64 = 2;
}

/// The part of kernel/src/space.rt that they use. No program runs here, so nothing calls it.
mod space {
    use crate::hal::Hal;

    pub fn check_user<H: Hal>(_: &mut H, _: u64, _: u64, _: u64, _: u64) -> bool {
        unreachable!()
    }

    pub fn write_user<H: Hal>(_: &mut H, _: u64, _: u64, _: &[u8]) -> bool {
        unreachable!()
    }

    pub fn read_user<H: Hal>(_: &mut H, _: u64, _: u64, _: &mut [u8], _: usize) {
        unreachable!()
    }

    pub fn user_pa<H: Hal>(_: &mut H, _: u64, _: u64, _: u64) -> Option<u64> {
        unreachable!()
    }
}

/// Where the kernel is told that the shared memory lies, and the device's address.
const BASE: u64 = 0x8030_0000;
const MAC: u64 = 0x5254_0012_3456;
/// A lane's page, and in it the index of the available ring, before its entries, and that of the used ring.
const LANE: usize = 4096;
const AVAILABLE: usize = 258;
const USED: usize = 514;
const BUFFERS: usize = 8192;
const LENGTH: usize = 2048;
/// The device's header, and how long a request is with it.
const HEADER: usize = 10;
const REQUEST: usize = HEADER + 42;

struct Card {
    area: Vec<u8>,
    /// How many requests of each lane the device has read from the available ring.
    taken: [u16; 2],
    /// The buffers that the device has, the first one lent in front.
    lent: Vec<u64>,
    /// The length that the device gives with every frame, and how many it still has.
    length: u32,
    frames: usize,
    /// How many it gave, and what the kernel sent.
    given: usize,
    sent: Vec<Vec<u8>>,
}

/// Who has 10.0.2.15? 10.0.2.2, at 52:55:0a:00:02:02, wants to know.
fn request() -> Vec<u8> {
    let asker = [0x52, 0x55, 10, 0, 2, 2, 10, 0, 2, 2];
    [&[0; HEADER][..], &[0xff; 6], &asker[..6], &[8, 6, 0, 1, 8, 0, 6, 4, 0, 1], &asker, &[0; 6], &[10, 0, 2, 15]].concat()
}

impl Card {
    /// The word at offset `at`, which must not be in a buffer that the device has.
    fn word(&mut self, at: u64) -> &mut [u8] {
        let at = at as usize;
        assert!(at < BUFFERS || !self.lent.contains(&((at - BUFFERS) as u64 / LENGTH as u64)), "the kernel touches a buffer that is on loan");
        &mut self.area[at..at + 8]
    }

    /// The number of N bytes at offset `at`.
    fn number<const N: usize>(&self, at: usize) -> u64 {
        self.area[at..at + N].iter().rev().fold(0, |sum, byte| sum << 8 | *byte as u64)
    }

    /// The memory that descriptor `head` of lane `l` names: where it starts, and how long it is.
    fn described(&self, l: usize, head: u64) -> (usize, usize) {
        let at = LANE * l + 16 * head as usize;
        ((self.number::<8>(at) - BASE) as usize, self.number::<4>(at + 8) as usize)
    }

    /// The device has done the request of lane `l` that starts at descriptor `head`.
    fn give(&mut self, l: usize, head: u64, length: u32) {
        let index = self.number::<2>(LANE * l + USED) as u16;
        let entry = LANE * l + USED + 2 + 8 * (index as usize % 16);
        self.area[entry..entry + 4].copy_from_slice(&(head as u32).to_le_bytes());
        self.area[entry + 4..entry + 8].copy_from_slice(&length.to_le_bytes());
        self.area[LANE * l + USED..][..2].copy_from_slice(&index.wrapping_add(1).to_le_bytes());
    }
}

impl hal::Hal for Card {
    fn shared_base(&self, _: u64) -> u64 {
        BASE
    }

    fn fence(&mut self) {}

    fn shared_read(&mut self, _: u64, at: u64) -> u64 {
        u64::from_le_bytes(self.word(at).try_into().unwrap())
    }

    fn shared_write(&mut self, _: u64, at: u64, value: u64) {
        self.word(at).copy_from_slice(&value.to_le_bytes());
    }

    fn ring_write16(&mut self, _: u64, at: u64, value: u16) {
        self.area[at as usize..][..2].copy_from_slice(&value.to_le_bytes());
    }

    /// Before the kernel sees the index of the used ring of lane 0, the device writes its next frame.
    fn ring_read16(&mut self, _: u64, at: u64) -> u16 {
        if at as usize == USED && self.frames > 0 && !self.lent.is_empty() {
            self.frames -= 1;
            self.given += 1;
            let b = self.lent.remove(0);
            let (from, room) = self.described(0, b);
            assert_eq!((from, room), (BUFFERS + LENGTH * b as usize, LENGTH));
            // The whole buffer is written, whatever the length says: behind the request there are other bytes.
            self.area[from..from + room].fill(0xa5);
            self.area[from..from + REQUEST].copy_from_slice(&request());
            self.give(0, b, self.length);
        }
        self.number::<2>(at as usize) as u16
    }

    fn ring_read32(&mut self, _: u64, at: u64) -> u32 {
        self.number::<4>(at as usize) as u32
    }

    fn register(&mut self, _: u64, at: u64) -> u32 {
        match at {
            0 => 0x7472_6976,
            4 | 8 => 1,
            0x10 => u32::MAX,
            0x34 => 1024,
            _ => 0,
        }
    }

    /// The device looks at its queues only when it is told to.
    fn set_register(&mut self, _: u64, at: u64, value: u32) {
        let l = value as usize;
        while at == 0x50 && self.taken[l] as u64 != self.number::<2>(LANE * l + AVAILABLE) {
            let head = self.number::<2>(LANE * l + AVAILABLE + 2 + 2 * (self.taken[l] as usize % 16));
            self.taken[l] = self.taken[l].wrapping_add(1);
            if l == 0 {
                self.lent.push(head);
            } else {
                let (from, length) = self.described(l, head);
                self.sent.push(self.area[from..from + length].to_vec());
                self.give(l, head, 0);
            }
        }
    }

    fn config_byte(&mut self, _: u64, at: u64) -> u8 {
        MAC.to_be_bytes()[2 + at as usize - 0x100]
    }

    fn time(&mut self) -> u64 {
        0
    }
}

/// A disk whose capacity changes: what each round of the two halves reads, low and high, the last for ever, and every access that the kernel made.
struct Disk {
    rounds: Vec<(u32, u32)>,
    did: Vec<u64>,
}

const FENCE: u64 = 0;

impl hal::Hal for Disk {
    fn fence(&mut self) {
        self.did.push(FENCE);
    }

    fn disk_size(&mut self, at: u64) -> u32 {
        let reads = self.did.iter().filter(|&&a| a != FENCE).count();
        self.did.push(at);
        let (low, high) = self.rounds[(reads / 2).min(self.rounds.len() - 1)];
        if at == 0x100 { low } else { high }
    }
}

/// The capacity is what two rounds in a row read, both halves of it, and both rounds are of this call.
fn capacities() {
    let mut never: Vec<_> = (0..1000).map(|i| (i % 2, 7)).collect();
    never.push((9, 9));
    for (rounds, count, low, high) in [
        (vec![(5, 1)], 2, 5, 1),
        // The first round reads 0, which is no reason to believe it.
        (vec![(0, 0), (1, 0)], 3, 1, 0),
        (vec![(1, 0), (2, 0)], 3, 2, 0),
        (vec![(5, 1), (5, 2)], 3, 5, 2),
        (vec![(5, 1), (6, 1)], 3, 6, 1),
        (vec![(1, 2), (2, 1)], 3, 2, 1),
        (vec![(1, 0), (2, 0), (1, 0)], 4, 1, 0),
        (vec![(3, 0), (4, 1), (3, 1), (4, 0), (3, 0)], 6, 3, 0),
        (never, 1002, 9, 9),
    ] {
        let mut disk = Disk { rounds, did: vec![] };
        assert_eq!(bus::capacity(&mut disk), low as u64 | (high as u64) << 32, "the capacity after {count} rounds");
        assert_eq!(disk.did, [FENCE, 0x100, FENCE, FENCE, 0x104, FENCE].repeat(count), "the accesses of {count} rounds");
    }
    // The next call reads two rounds of its own, and does not compare its first with what the call before found.
    let mut disk = Disk { rounds: vec![(7, 0)], did: vec![] };
    assert_eq!(bus::capacity(&mut disk), 7);
    (disk.rounds, disk.did) = (vec![(7, 0), (8, 0)], vec![]);
    assert_eq!((bus::capacity(&mut disk), disk.did.len()), (8, 18));
}

/// A checksum that comes out as 0 is sent as 0 in TCP (RFC 9293, 3.1), and as all ones in UDP, where 0 says that there is none (RFC 768). In the second case
/// the other words add up to a multiple of 65535, in the first to one less, and in the third to one more.
fn checksums() {
    let (mac, ip, there, to) = (0x5254_00c0_ffee, 0x0a00_020f, 0x0200_a1b2_c3d4, 0x0a00_0202);
    for (i, tcp, udp) in [(0, 1, 1), (1, 0, 0xffff), (2, 0xfffe, 0xfffe)] {
        let m = packet::Mark { seq: 0x0123_7328 + i as u32, ack: 0xffff_ff9d, flags: 16, window: 4096 };
        let segment = packet::tcp(mac, ip, there, to, 80, 5002, m, &[]);
        let datagram = packet::udp(mac, ip, there, to, 2001, 4000, &[0xd0, 0x57 + i]);
        for (what, mut frame, at, end, check) in [("TCP", segment, 60, 64, tcp), ("UDP", datagram, 50, 54, udp)] {
            assert_eq!(u16::from_be_bytes([frame[at], frame[at + 1]]), check, "the checksum of {what}, case {i}");
            // The receiver takes no other checksum, but all ones are as good as 0 to it (RFC 1071), and in UDP it may be left out.
            for field in 0..=u16::MAX {
                frame[at..at + 2].copy_from_slice(&field.to_be_bytes());
                let taken = !matches!(packet::sort(there, to, &frame[HEADER..end]), packet::Sorted::Drops(_));
                assert_eq!(taken, field % 65535 == check % 65535 || what == "UDP" && field == 0, "{what} with the checksum {field:#06x}, case {i}");
            }
        }
    }
}

fn main() {
    checksums();
    capacities();
    let mut card = Card { area: vec![0; 40960], taken: [0; 2], lent: vec![], length: 0, frames: 0, given: 0, sent: vec![] };
    let mut net = net::Net::EMPTY;
    net::start(&mut net, &mut card);
    assert_eq!(card.lent.len(), 16);
    // A frame has an answer if it is a whole request, and the kernel reads no more than the buffer has.
    for length in [0, 1, 9, 10, 11, 23, 24, 43, 51, 52, 53, 70, 1524, 2047, 2048, 2049, 4096, 65536, u32::MAX] {
        // One frame, as many as there are buffers, and more than that, which take one interrupt for each 16.
        let mut runs = vec![(1, vec![1]), (16, vec![16]), (40, vec![16, 16, 8])];
        if length as usize == REQUEST {
            // The indices of the rings of both lanes have 16 bits, and start again from 0.
            runs.push((65536, vec![16; 4096]));
        }
        for (frames, rounds) in runs {
            (card.length, card.frames) = (length, frames);
            for round in rounds {
                (card.given, card.sent) = (0, vec![]);
                net::collect(&mut net, &mut card);
                assert_eq!(card.given, round, "frames that an interrupt takes, of length {length}");
                assert_eq!(card.lent.len(), 16, "buffers that the device has after it");
                assert_eq!(card.sent.len(), if length as usize >= REQUEST { round } else { 0 }, "answers to frames of length {length}");
                for answer in &card.sent {
                    assert_eq!(answer.len(), REQUEST);
                    assert_eq!(answer[..HEADER], [0; HEADER]);
                    assert_eq!(answer[HEADER..HEADER + 6], request()[HEADER + 6..HEADER + 12]);
                    assert_eq!(answer[HEADER + 6..HEADER + 12], MAC.to_be_bytes()[2..]);
                }
            }
        }
    }
    // Our own numbers start again from 0 too, which takes longer than a test on QEMU has. So many bytes were sent, from number 2 ^ 32 - 2 on.
    let syn = socket::Syn { mac: 0, peer: 0, far: 0, seq: 0 };
    for (bytes, ack, taken) in [(0, u32::MAX - 1, 1), (0, 1, 0), (5, 2, 1), (5, 3, 1), (5, u32::MAX, 1), (5, 4, 0)] {
        let mut s = socket::meet(80, syn, u32::MAX - 2);
        socket::sent(&mut s, bytes);
        let g = packet::Segment { mac: 0, from: 0, sport: 0, dport: 80, seq: 1, ack, flags: 16, window: 0, at: 0, len: 1 };
        assert_eq!((socket::take_in(&mut s, g, &[7]), s.bytes.len), (true, taken), "a byte that comes with an ACK of {ack} after {bytes} bytes");
    }
    println!("frames: lengths that QEMU does not give, more frames than buffers, indices and numbers that start again, checksums of 0, and a capacity that changes");
}
