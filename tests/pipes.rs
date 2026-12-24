//! What the reference tests leave out of pipe, and of read, write and close on the ends of pipes: when a call waits and what ends the wait, what it
//! returns, that the bytes come in order, and how many pipes there are. `scripts/run-qemu.sh` starts this as the initial process. It
//! says that all was as it should be; a check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicIsize, AtomicUsize, Ordering::SeqCst};
use user_lib::{close, dup, exit, fork, mmap, munmap, pipe, read, sleep_blocking, thread_create, wait, waittid, write};

/// The bytes that a pipe holds, and more than it holds.
static FULL: [u8; 4096] = [7; 4096];
static MORE: [u8; 5000] = [9; 5000];

/// A new pipe. The ends get the least free descriptors, the one for reading first.
fn ends() -> (usize, usize) {
    let mut fds = [0; 2];
    assert_eq!(pipe(&mut fds), 0);
    (fds[0], fds[1])
}

fn shut(pipe: (usize, usize)) {
    assert_eq!(close(pipe.0), 0);
    assert_eq!(close(pipe.1), 0);
}

/// Runs `body` in a child, which must end well.
fn child(body: impl FnOnce()) {
    if fork() == 0 {
        body();
        exit(0);
    }
}

fn ended(children: usize) {
    for _ in 0..children {
        let mut code = -1;
        assert!(wait(&mut code) > 0);
        assert_eq!(code, 0);
    }
}

/// Reads `count` bytes that all are `byte`.
fn takes(fd: usize, byte: u8, count: usize) {
    let mut left = count;
    let mut buffer = [0; 512];
    while left > 0 {
        let n = read(fd, &mut buffer[..left.min(512)]);
        assert!(n > 0);
        assert!(buffer[..n as usize].iter().all(|x| *x == byte));
        left -= n as usize;
    }
}

/// A buffer that is not the program's.
fn nowhere() -> &'static mut [u8] {
    // SAFETY: no Rust code reads or writes through the slice; the kernel, which gets its address, refuses it.
    unsafe { core::slice::from_raw_parts_mut((1 << 30) as *mut u8, 6) }
}

/// What a call that a thread makes returns, once it does. Before that it is `WAITS`.
const WAITS: isize = -100;
static ANSWER: AtomicIsize = AtomicIsize::new(WAITS);
static FD: AtomicUsize = AtomicUsize::new(0);

fn reads(count: usize) -> ! {
    let mut buffer = [0; 512];
    ANSWER.store(read(FD.load(SeqCst), &mut buffer[..count]), SeqCst);
    exit(0)
}

fn writes(count: usize) -> ! {
    ANSWER.store(write(FD.load(SeqCst), &MORE[..count]), SeqCst);
    exit(0)
}

/// Starts a thread that calls read or write for `fd`, and sees that the call does not return. Then `ends_it` is done, and the call returns `answer`.
fn waits(call: fn(usize) -> !, fd: usize, count: usize, ends_it: impl FnOnce(), answer: isize) {
    ANSWER.store(WAITS, SeqCst);
    FD.store(fd, SeqCst);
    let thread = thread_create(call as usize, count);
    assert!(thread > 0);
    sleep_blocking(30);
    assert_eq!(ANSWER.load(SeqCst), WAITS);
    ends_it();
    assert_eq!(waittid(thread as usize), 0);
    assert_eq!(ANSWER.load(SeqCst), answer);
}

fn refusals() {
    let (from, to) = ends();
    assert_eq!((from, to), (3, 4));
    // Each end does one thing.
    assert_eq!(write(from, b"x"), -1);
    assert_eq!(read(to, &mut [0]), -1);
    // No bytes are none, though a writer is there.
    assert_eq!(read(from, &mut []), 0);
    assert_eq!(write(to, &[]), 0);
    // A call with a bad address fails at once, and moves nothing.
    assert_eq!(read(from, nowhere()), -1);
    assert_eq!(write(to, nowhere()), -1);
    assert_eq!(write(to, b"kept"), 4);
    assert_eq!(read(from, nowhere()), -1);
    // A read returns what is there, and does not wait for more.
    let mut buffer = [0; 32];
    assert_eq!(read(from, &mut buffer[..3]), 3);
    assert_eq!(&buffer[..3], b"kep");
    assert_eq!(read(from, &mut buffer), 1);
    assert_eq!(buffer[0], b't');
    // Without a reader nothing is written, and dup made another reader.
    assert_eq!(dup(from), 5);
    assert_eq!(close(from), 0);
    assert_eq!(write(to, b"x"), 1);
    assert_eq!(close(5), 0);
    assert_eq!(write(to, b"x"), -1);
    assert_eq!(close(to), 0);
    // A buffer of which only the first byte is the program's is as bad as one that is not. The page after it is not mapped.
    let (from, to) = ends();
    const PAGE: usize = 0x2000_0000;
    assert_eq!(mmap(PAGE, 4096, 3), 0);
    // SAFETY: the first byte is in the page, and no Rust code reads or writes through the slice.
    let edge = unsafe { core::slice::from_raw_parts_mut((PAGE + 4095) as *mut u8, 6) };
    assert_eq!(write(to, b"kept"), 4);
    assert_eq!(read(from, edge), -1);
    assert_eq!(write(to, edge), -1);
    assert_eq!(read(from, &mut buffer), 4);
    // The two words may be at any address, also one that is not a multiple of 8, and nothing beside them changes.
    // SAFETY: the bytes are in the page, which nothing else uses, and the two words are read as bytes.
    let words = unsafe { core::slice::from_raw_parts_mut((PAGE + 1000) as *mut u8, 24) };
    words.fill(0xaa);
    // SAFETY: only the address of the slice is used.
    let answer: isize;
    unsafe { core::arch::asm!("ecall", inlateout("a0") PAGE + 1003 => answer, in("a7") 59) };
    assert_eq!(answer, 0);
    let mut expected = [0xaa; 24];
    expected[3..19].copy_from_slice(&[5, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(*words, expected);
    shut((5, 6));
    shut((from, to));
    assert_eq!(munmap(PAGE, 4096), 0);
    // Nothing is made for an address that is not the program's, and none of the descriptors is taken.
    // SAFETY: as in `nowhere`.
    assert_eq!(pipe(unsafe { core::slice::from_raw_parts_mut((1 << 30) as *mut usize, 2) }), -1);
    assert_eq!(ends(), (3, 4));
    shut((3, 4));
}

/// Byte `i` of what goes through the pipe in `in_order`.
fn pattern(i: usize) -> u8 {
    (i * 31 + i / 251) as u8
}

fn apart() {
    // Pipes have nothing to do with each other, and fork, close and pipe leave the bytes of the others alone.
    let first = ends();
    let second = ends();
    assert_eq!(write(first.1, b"one"), 3);
    assert_eq!(write(second.1, b"two"), 3);
    child(|| {
        shut(ends());
        assert_eq!(read(first.0, &mut [0]), 1);
    });
    ended(1);
    let mut buffer = [0; 8];
    assert_eq!(read(second.0, &mut buffer), 3);
    assert_eq!(&buffer[..3], b"two");
    assert_eq!(read(first.0, &mut buffer), 2);
    assert_eq!(&buffer[..2], b"ne");
    // A pipe that has one end left is not made anew.
    assert_eq!(close(first.0), 0);
    let third = ends();
    assert_eq!(write(first.1, b"x"), -1);
    assert_eq!(close(third.1), 0);
    assert_eq!(read(third.0, &mut buffer), 0);
    assert_eq!(close(third.0), 0);
    assert_eq!(close(first.1), 0);
    assert_eq!(write(second.1, b"last"), 4);
    assert_eq!(close(second.1), 0);
    let fourth = ends();
    assert_eq!(read(second.0, &mut buffer), 4);
    assert_eq!(&buffer[..4], b"last");
    shut(fourth);
    assert_eq!(close(second.0), 0);
}

fn in_order() {
    // The writer writes 700 bytes at a time and the reader reads up to 333, so that they go round the pipe several times and both have to
    // wait. After the last byte the reader finds the end.
    const ALL: usize = 21_000;
    let (from, to) = ends();
    child(|| {
        assert_eq!(close(from), 0);
        let mut piece = [0; 700];
        for start in (0..ALL).step_by(700) {
            for (i, byte) in piece.iter_mut().enumerate() {
                *byte = pattern(start + i);
            }
            assert_eq!(write(to, &piece), 700);
        }
    });
    assert_eq!(close(to), 0);
    let mut seen = 0;
    let mut buffer = [0; 333];
    loop {
        let n = read(from, &mut buffer);
        assert!(n >= 0);
        if n == 0 {
            break;
        }
        for byte in &buffer[..n as usize] {
            assert_eq!(*byte, pattern(seen));
            seen += 1;
        }
    }
    assert_eq!(seen, ALL);
    assert_eq!(read(from, &mut buffer), 0);
    assert_eq!(close(from), 0);
    ended(1);
}

fn whole_pieces() {
    // Two writers. Each piece of 1000 bytes comes through in one piece.
    let (from, to) = ends();
    for letter in [b'a', b'b'] {
        child(|| {
            let piece = [letter; 1000];
            for _ in 0..12 {
                assert_eq!(write(to, &piece), 1000);
            }
        });
    }
    assert_eq!(close(to), 0);
    let mut counts = [0; 2];
    for _ in 0..24 {
        let mut first = [0];
        assert_eq!(read(from, &mut first), 1);
        takes(from, first[0], 999);
        counts[(first[0] - b'a') as usize] += 1;
    }
    assert_eq!(counts, [12, 12]);
    assert_eq!(read(from, &mut [0]), 0);
    assert_eq!(close(from), 0);
    ended(2);
}

fn waiting() {
    let (from, to) = ends();
    // A reader waits for a byte. One is enough.
    waits(reads, from, 10, || assert_eq!(write(to, b"a"), 1), 1);
    waits(reads, from, 10, || assert_eq!(write(to, b"abc"), 3), 3);
    // A pipe holds 4096 bytes. A writer waits until there is room for all that it writes.
    assert_eq!(write(to, &FULL), 4096);
    let frees = || {
        takes(from, 7, 9);
        sleep_blocking(30);
        assert_eq!(ANSWER.load(SeqCst), WAITS);
        takes(from, 7, 1);
    };
    waits(writes, to, 10, frees, 10);
    takes(from, 7, 4086);
    takes(from, 9, 10);
    // More than a pipe holds is written in part, as much as there is room for, and waits for room for one byte.
    assert_eq!(write(to, &MORE), 4096);
    waits(writes, to, 5000, || takes(from, 9, 96), 96);
    takes(from, 9, 4096);
    assert_eq!(write(to, &FULL[..4000]), 4000);
    assert_eq!(write(to, &MORE), 96);
    // The last reader goes while a writer waits.
    waits(writes, to, 1, || assert_eq!(close(from), 0), -1);
    assert_eq!(close(to), 0);

    // The pipe that is made now is empty, though the last one was full. A thread of the reader's own process closes the last writer.
    let (from, to) = ends();
    waits(reads, from, 10, || assert_eq!(close(to), 0), 0);
    assert_eq!(close(from), 0);
    // A thread closes the end that another one waits at.
    let (from, to) = ends();
    waits(reads, from, 10, || assert_eq!(close(from), 0), -1);
    assert_eq!(close(to), 0);
    let (from, to) = ends();
    assert_eq!(write(to, &FULL), 4096);
    waits(writes, to, 1, || assert_eq!(close(to), 0), -1);
    assert_eq!(close(from), 0);
}

fn endings() {
    // The last writer is a process that ends, by exit or by a fault, without closing anything. The reader waits already.
    for faults in [false, true] {
        let (from, to) = ends();
        let pid = fork();
        if pid == 0 {
            sleep_blocking(30);
            if faults {
                // SAFETY: none: the address is not mapped, and the store is to end the process.
                unsafe { (8 as *mut u8).write_volatile(1) };
            }
            exit(0);
        }
        assert_eq!(close(to), 0);
        assert_eq!(read(from, &mut [0]), 0);
        assert_eq!(close(from), 0);
        let mut code = 0;
        assert_eq!(wait(&mut code), pid);
        assert_eq!(code == 0, !faults);
    }
}

fn how_many() {
    // A process has 16 descriptors, so six pipes fit beside the first three, and one descriptor is left, which is too few.
    let six = || {
        for i in 0..6 {
            let made = ends();
            assert_eq!(made, (3 + 2 * i, 4 + 2 * i));
            assert_eq!(write(made.1, b"left"), 4);
        }
        assert_eq!(pipe(&mut [0; 2]), -1);
    };
    let forget = || (3..15).for_each(|fd| assert_eq!(close(fd), 0));
    // There are 16 pipes: six here, six of the child and four of its child, which gets no more, though it has descriptors.
    six();
    child(|| {
        forget();
        six();
        child(|| {
            forget();
            for _ in 0..4 {
                ends();
            }
            assert_eq!(pipe(&mut [0; 2]), -1);
            shut((9, 10));
            assert_eq!(ends(), (9, 10));
        });
        ended(1);
    });
    ended(1);
    forget();
    // All are free again, and empty.
    for _ in 0..40 {
        let (from, to) = ends();
        assert_eq!(close(to), 0);
        assert_eq!(read(from, &mut [0]), 0);
        assert_eq!(close(from), 0);
    }
}

#[no_mangle]
pub fn main() -> i32 {
    refusals();
    apart();
    in_order();
    whole_pieces();
    waiting();
    endings();
    how_many();
    println!("the pipes are as they should be");
    0
}
