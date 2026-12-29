//! Runs the erased kernel/src/net.rt and what it uses on the host, against a network device that does what QEMU's never does: it says that a frame is shorter than
//! the device's own header or longer than its buffer, and it always has another frame for a buffer. Then the numbers
//! that a test on QEMU meets only by chance: our own that start again, and a checksum of 0. scripts/rt2rs-check.sh compiles and runs it.

#![allow(dead_code)]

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

/// The part of kernel/src/hal.rt that they use.
mod hal {
    pub trait Hal {
        fn read_u8(&self, pa: u64) -> u8;
        fn wire_base(&self) -> u64;
        fn net_register(&mut self, at: u64) -> u32;
        fn set_net_register(&mut self, at: u64, value: u32);
        fn net_mac(&mut self) -> u64;
        fn wire_read(&mut self, at: u64) -> u64;
        fn wire_write(&mut self, at: u64, value: u64);
        fn net_post(&mut self, l: u64, turn: u64, head: u64);
        fn net_done(&mut self, l: u64, turn: u64) -> Option<(u32, u32)>;
        fn time(&mut self) -> u64;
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

const BUFFERS: usize = 8192;
const LENGTH: usize = 2048;
/// The device's header, and how long a request is with it.
const HEADER: usize = 10;
const REQUEST: usize = HEADER + 42;

struct Card {
    area: Vec<u8>,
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
}

impl hal::Hal for Card {
    fn read_u8(&self, _: u64) -> u8 {
        unreachable!()
    }

    fn wire_base(&self) -> u64 {
        0x8030_0000
    }

    fn net_register(&mut self, at: u64) -> u32 {
        match at {
            0 => 0x7472_6976,
            4 | 8 => 1,
            0x10 => u32::MAX,
            0x34 => 1024,
            _ => 0,
        }
    }

    fn set_net_register(&mut self, _: u64, _: u32) {}

    fn net_mac(&mut self) -> u64 {
        0x5254_0012_3456
    }

    fn wire_read(&mut self, at: u64) -> u64 {
        u64::from_le_bytes(self.word(at).try_into().unwrap())
    }

    fn wire_write(&mut self, at: u64, value: u64) {
        self.word(at).copy_from_slice(&value.to_le_bytes());
    }

    fn net_post(&mut self, l: u64, _: u64, head: u64) {
        if l == 0 {
            self.lent.push(head);
        } else {
            let length = self.wire_read(4096 + 8) as usize;
            self.sent.push(self.area[6144..6144 + length].to_vec());
        }
    }

    fn time(&mut self) -> u64 {
        0
    }

    fn net_done(&mut self, l: u64, _: u64) -> Option<(u32, u32)> {
        if l == 1 {
            return Some((0, 0));
        }
        if self.frames == 0 || self.lent.is_empty() {
            return None;
        }
        self.frames -= 1;
        self.given += 1;
        let b = self.lent.remove(0);
        // The whole buffer is written, whatever the length says: behind the request there are other bytes.
        let from = BUFFERS + LENGTH * b as usize;
        self.area[from..from + LENGTH].fill(0xa5);
        self.area[from..from + REQUEST].copy_from_slice(&request());
        Some((b as u32, self.length))
    }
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
    let mut card = Card { area: vec![0; 40960], lent: vec![], length: 0, frames: 0, given: 0, sent: vec![] };
    let mut net = net::Net::EMPTY;
    net::start(&mut net, &mut card);
    assert_eq!(card.lent.len(), 16);
    // A frame has an answer if it is a whole request, and the kernel reads no more than the buffer has.
    for length in [0, 1, 9, 10, 11, 23, 24, 43, 51, 52, 53, 70, 1524, 2047, 2048, 2049, 4096, 65536, u32::MAX] {
        // One frame, as many as there are buffers, and more than that, which take one interrupt for each 16.
        for (frames, rounds) in [(1, vec![1]), (16, vec![16]), (40, vec![16, 16, 8])] {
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
    println!("frames: lengths that QEMU does not give, more frames than buffers, numbers that start again, and checksums of 0");
}
