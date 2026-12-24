//! What openat, write and read do to files of the disk that are made, written, written over and emptied, and what they do when
//! the disk is full or the threads of a process write to one file. `scripts/run-qemu.sh` boots it twice on one disk. The first run ends with the disk full. The
//! second finds the file that says so, and checks that everything is as the first left it. It exits with 0 if all is as it should
//! be; a check that fails ends it with the number of its line.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{close, dup, exec, exit, fork, open, read, thread_create, waittid, write, yield_, OpenFlags};

fn check(line: u32, holds: bool) {
    if !holds {
        println!("line {} does not hold", line);
        exit(line as i32);
    }
}

macro_rules! check {
    ($holds:expr) => {
        check(line!(), $holds)
    };
}

const PIECE: usize = 30_000;
static mut BUFFER: [u8; PIECE] = [0; PIECE];

/// Byte `i` of a file that is made of the seed `seed`. No block is like another.
fn byte(seed: usize, i: usize) -> u8 {
    (i / 512 * 7 + i * 3 + seed) as u8
}

/// Writes bytes `from` to `to` of such a file, and returns how many went in.
fn put(fd: usize, seed: usize, from: usize, to: usize) -> usize {
    // SAFETY: only the main thread uses BUFFER, and no other borrow of it lives.
    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(BUFFER) };
    let mut at = from;
    while at < to {
        let n = PIECE.min(to - at);
        for (i, b) in buffer[..n].iter_mut().enumerate() {
            *b = byte(seed, at + i);
        }
        let done = write(fd, &buffer[..n]);
        if done < 0 {
            break;
        }
        at += done as usize;
        if done as usize != n {
            break;
        }
    }
    at - from
}

/// Whether the rest of `fd` is bytes `from` to `to` of such a file.
fn has(fd: usize, seed: usize, from: usize, to: usize) -> bool {
    // SAFETY: as in `put`.
    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(BUFFER) };
    let mut at = from;
    loop {
        let n = read(fd, buffer);
        if n <= 0 {
            return n == 0 && at == to;
        }
        if !buffer[..n as usize].iter().enumerate().all(|(i, b)| *b == byte(seed, at + i)) {
            return false;
        }
        at += n as usize;
    }
}

fn opened(path: &str, flags: OpenFlags) -> usize {
    let fd = open(path, flags);
    check!(fd >= 3);
    fd as usize
}

/// More than the 156 blocks that an inode and its first list have, and not a whole number of blocks.
const LARGE: usize = 150_001;
const NEW: OpenFlags = OpenFlags::from_bits_truncate(1 << 9 | 1);

/// The small calls: what is allowed, and where the bytes go.
fn small() {
    // No such flags, and names that no file can have.
    // SAFETY: the bits only go to the kernel, which is to refuse them.
    check!(open("a\0", unsafe { OpenFlags::from_bits_unchecked(1 << 9 | 4) }) == -1);
    check!(open("a\0", unsafe { OpenFlags::from_bits_unchecked(1 << 11 | 1 << 9) }) == -1);
    check!(open("a\0", OpenFlags::CREATE | OpenFlags::WRONLY | OpenFlags::RDWR) == -1);
    check!(open("\0", NEW) == -1);
    check!(open("a name of twenty-eight bytes\0", NEW) == -1);
    check!(open("a\0", OpenFlags::TRUNC | OpenFlags::WRONLY) == -1);
    check!(open("a\0", OpenFlags::RDONLY) == -1);
    let long = opened("a name of twenty-seven byte\0", NEW);
    check!(write(long, b"27") == 2);
    check!(close(long) == 0);

    // CREATE alone makes a file that can only be read, and one for writing only cannot be read.
    let mut bytes = [0u8; 2000];
    let fd = opened("a\0", OpenFlags::CREATE);
    check!(write(fd, b"x") == -1);
    check!(read(fd, &mut bytes) == 0);
    check!(close(fd) == 0);
    let fd = opened("a\0", OpenFlags::WRONLY);
    check!(write(fd, b"hello, world") == 12);
    check!(read(fd, &mut bytes) == -1);
    // What dup made writes on from the same place, and a place opened anew starts over and shortens nothing.
    let other = dup(fd) as usize;
    check!(write(other, b", again") == 7);
    check!(close(other) == 0);
    check!(write(fd, b"") == 0);
    // A buffer that is not the program's: nothing is written, and the place stays.
    // SAFETY: no Rust code reads through the slice; the kernel, which gets its address, refuses it.
    check!(write(fd, unsafe { core::slice::from_raw_parts(0x7000_0000 as *const u8, 6) }) == -1);
    check!(write(fd, b".") == 1);
    check!(close(fd) == 0);
    let fd = opened("a\0", OpenFlags::RDWR);
    check!(write(fd, b"HELLO") == 5);
    check!(read(fd, &mut bytes) == 15 && &bytes[..15] == b", world, again.");
    check!(close(fd) == 0);
    let fd = opened("a\0", OpenFlags::RDONLY);
    check!(read(fd, &mut bytes) == 20 && &bytes[..20] == b"HELLO, world, again.");
    check!(close(fd) == 0);

    // A file that is emptied while another descriptor is far into it: there are zeros up to that descriptor's place.
    let far = opened("a\0", OpenFlags::WRONLY);
    check!(put(far, 1, 0, 1500) == 1500);
    let fd = opened("a\0", OpenFlags::TRUNC | OpenFlags::RDWR);
    check!(read(fd, &mut bytes) == 0);
    check!(write(far, b"end") == 3);
    check!(read(fd, &mut bytes) == 1503);
    check!(bytes[..1500].iter().all(|b| *b == 0) && &bytes[1500..1503] == b"end");
    check!(close(fd) == 0);
    check!(close(far) == 0);

    // CREATE empties a file that is there, as TRUNC does.
    let fd = opened("a\0", OpenFlags::CREATE | OpenFlags::RDWR);
    check!(read(fd, &mut bytes) == 0);
    check!(close(fd) == 0);

    // Without a descriptor for it, no file is made and none is emptied.
    let fd = opened("a\0", OpenFlags::WRONLY);
    check!(write(fd, b"kept") == 4);
    let mut last = fd;
    loop {
        let next = dup(fd);
        if next < 0 {
            break;
        }
        last = next as usize;
    }
    check!(open("b\0", NEW) == -1);
    check!(open("a\0", NEW) == -1);
    for fd in fd..=last {
        check!(close(fd) == 0);
    }
    check!(open("b\0", OpenFlags::RDONLY) == -1);
    let fd = opened("a\0", OpenFlags::RDONLY);
    check!(read(fd, &mut bytes) == 4 && &bytes[..4] == b"kept");
    check!(close(fd) == 0);
}

/// The descriptor that the threads of `together` write through.
const SHARED: usize = 3;
const RECORD: usize = 100;

/// A thread that writes records of the byte `letter` until the descriptor is closed, and exits with how many went in.
fn appends(letter: usize) -> ! {
    let record = [letter as u8; RECORD];
    let mut count = 0;
    loop {
        let n = write(SHARED, &record);
        if n < 0 {
            exit(count);
        }
        check!(n == RECORD as isize);
        count += 1;
        yield_();
    }
}

/// Reads on in `fd` to the end, and returns how many records are zeros, of `a` and of `b`. Each must be whole, and none may be
/// zeros after one that is not.
fn records(fd: usize) -> [usize; 3] {
    let mut count = [0; 3];
    let mut record = [0u8; RECORD];
    loop {
        let n = read(fd, &mut record);
        if n == 0 {
            return count;
        }
        check!(n == RECORD as isize && record.iter().all(|b| *b == record[0]));
        let kind = [0, b'a', b'b'].iter().position(|b| *b == record[0]);
        check!(kind.is_some() && (kind != Some(0) || count[1] + count[2] == 0));
        count[kind.unwrap()] += 1;
    }
}

/// Two threads write through one descriptor, while the main thread reads the file, empties it and closes the descriptor.
fn together() {
    check!(opened("both\0", NEW) == SHARED);
    let reader = opened("both\0", OpenFlags::RDONLY);
    let threads = [b'a', b'b'].map(|letter| thread_create(appends as usize, letter as usize));
    check!(threads.iter().all(|thread| *thread > 0));
    let mut seen = [0; 3];
    for _ in 0..20 {
        yield_();
        for (sum, n) in seen.iter_mut().zip(records(reader)) {
            *sum += n;
        }
    }
    check!(seen[0] == 0 && seen[1] > 0 && seen[2] > 0);
    // While they are there, neither fork nor exec does anything.
    check!(fork() == -1);
    check!(exec("ch2b_hello_world\0", &[core::ptr::null()]) == -1);
    // The place of the descriptor stays, so there are zeros up to where the next record goes.
    let emptied = opened("both\0", OpenFlags::TRUNC);
    for _ in 0..20 {
        yield_();
    }
    check!(close(SHARED) == 0);
    let wrote: isize = threads.iter().map(|thread| waittid(*thread as usize)).sum();
    check!(write(SHARED, b"x") == -1);
    let left = records(emptied);
    check!(left.iter().all(|n| *n > 0) && left.iter().sum::<usize>() == wrote as usize);
    check!(close(emptied) == 0);
    check!(close(reader) == 0);
}

/// Two files that grow by turns, so that their blocks lie mixed on the disk. The sizes leave parts of blocks.
fn large() {
    let (one, two) = (opened("one\0", NEW), opened("two\0", NEW));
    let step = 7_001;
    let mut at = 0;
    while at < LARGE {
        let to = LARGE.min(at + step);
        check!(put(one, 1, at, to) == to - at);
        check!(put(two, 2, at, to) == to - at);
        at = to;
    }
    check!(close(one) == 0);
    check!(close(two) == 0);
}

/// A descriptor of the file `short`, which has 4 bytes, with its place at 1500.
fn past_the_end() -> usize {
    let far = opened("short\0", NEW);
    check!(put(far, 1, 0, 1500) == 1500);
    let fd = opened("short\0", NEW);
    check!(write(fd, b"kept") == 4);
    check!(close(fd) == 0);
    far
}

/// What a write through it does once the disk is full: the block that `short` has fills up with zeros, and nothing goes in. If the
/// buffer is not the program's, not even that happens.
fn fails_past_the_end(far: usize) {
    let mut bytes = [0u8; 600];
    // SAFETY: as in `small`.
    check!(write(far, unsafe { core::slice::from_raw_parts(0x7000_0000 as *const u8, 6) }) == -1);
    let fd = opened("short\0", OpenFlags::RDONLY);
    check!(read(fd, &mut bytes) == 4 && &bytes[..4] == b"kept");
    check!(write(far, b"end") == -1);
    check!(read(fd, &mut bytes) == 508 && bytes[..508].iter().all(|b| *b == 0));
    check!(close(fd) == 0);
    check!(close(far) == 0);
}

/// Writes until there is no block left, and returns how long the file got.
fn fill() -> usize {
    let fd = opened("full\0", NEW);
    let size = put(fd, 3, 0, usize::MAX);
    check!(size > LARGE && size % 512 == 0);
    check!(write(fd, b"x") == -1);
    check!(close(fd) == 0);
    size
}

/// The file `full` has `size` bytes, and no more go in; but what it has can be written over.
fn stays_full(size: usize) {
    let fd = opened("full\0", OpenFlags::RDWR);
    check!(put(fd, 3, 0, 600) == 600);
    check!(has(fd, 3, 600, size));
    check!(write(fd, b"x") == -1);
    check!(close(fd) == 0);
    for (path, seed) in [("one\0", 1), ("two\0", 2)] {
        let fd = opened(path, OpenFlags::RDONLY);
        check!(has(fd, seed, 0, LARGE));
        check!(close(fd) == 0);
    }
}

#[no_mangle]
pub fn main() -> i32 {
    let mut size = [0u8; 8];
    let kept = open("size\0", OpenFlags::RDONLY);
    if kept >= 0 {
        check!(read(kept as usize, &mut size) == 8);
        check!(close(kept as usize) == 0);
        stays_full(usize::from_le_bytes(size));
        check!(records(opened("both\0", OpenFlags::RDONLY)).iter().all(|n| *n > 0));
        println!("the disk kept every file");
        return 0;
    }
    small();
    together();
    large();
    // This block is taken before the disk is full.
    let fd = opened("size\0", NEW);
    check!(write(fd, &size) == 8);
    let far = past_the_end();
    let first = fill();
    fails_past_the_end(far);
    stays_full(first);
    // Emptying a file gives all its blocks back, and the next one that grows gets them, with the lists.
    check!(close(opened("one\0", OpenFlags::TRUNC | OpenFlags::WRONLY)) == 0);
    let more = opened("more\0", NEW);
    let got = put(more, 4, 0, usize::MAX);
    check!(got >= LARGE && got < LARGE + 512);
    check!(close(opened("more\0", OpenFlags::TRUNC | OpenFlags::WRONLY)) == 0);
    let one = opened("one\0", OpenFlags::WRONLY);
    check!(put(one, 1, 0, LARGE) == LARGE);
    check!(close(one) == 0);
    stays_full(first);
    check!(close(fd) == 0);
    let fd = opened("size\0", OpenFlags::WRONLY);
    check!(write(fd, &first.to_le_bytes()) == 8);
    check!(close(fd) == 0);
    println!("the files are written as they should be; the last one got {} bytes", first);
    0
}
