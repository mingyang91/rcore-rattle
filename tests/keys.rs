//! What the console sends, and those who read it: bytes that come before anybody reads, more of them than the kernel keeps, two processes that read
//! at once, one that is killed while it waits, one that handles a signal then, a read that fails, and `key_pressed`. `scripts/shell.py` types what each line that ends in `: ` asks for, and waits first where the
//! line says so. A check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use user_lib::{
    close, exit, fork, get_time, getpid, kill, pipe, read, sigaction, sigreturn, sleep_blocking, thread_create, wait, waittid, write, yield_, SignalAction,
    SignalFlags, SIGKILL, SIGUSR1,
};

/// key_pressed (3001), which the library does not have: 1 if a byte of the console is there to read, and 0 if none is.
fn key_pressed() -> isize {
    let answer: isize;
    // SAFETY: the call takes nothing and writes nothing.
    unsafe { core::arch::asm!("ecall", lateout("a0") answer, in("a7") 3001) };
    answer
}

/// The next byte, for which it waits.
fn key() -> u8 {
    let mut byte = [0];
    assert_eq!(read(0, &mut byte), 1);
    byte[0]
}

/// Computes until a byte is there, and for `ms` more, and says how many turns it took.
fn compute(ms: isize) -> usize {
    let mut turns = 0;
    while key_pressed() == 0 {
        turns += 1;
    }
    let start = get_time();
    while get_time() < start + ms {
        turns += 1;
    }
    turns
}

/// Four digits for each number from 0 on: a thousand bytes, of which none can go missing, come twice or change places unseen.
fn numbers() {
    for i in 0..250 {
        for unit in [1000, 100, 10, 1] {
            assert_eq!(key(), b'0' + (i / unit % 10) as u8);
        }
    }
    assert_eq!(key_pressed(), 0);
}

static WAITS: AtomicBool = AtomicBool::new(false);
static READ: AtomicBool = AtomicBool::new(false);
static BYTE: AtomicU8 = AtomicU8::new(7);

/// Gives the others so many turns that whoever is about to wait does.
fn settle() {
    for _ in 0..100 {
        yield_();
    }
}

/// Asks for the byte that the main thread waits for, and computes until that thread has read it. Its place stays as it was until then.
fn ask() {
    while !WAITS.load(SeqCst) {
        yield_();
    }
    settle();
    println!("one more, which another thread asks for: ");
    while !READ.load(SeqCst) {
        assert!([7, b'z'].contains(&BYTE.load(SeqCst)));
    }
    exit(0)
}

static HANDLED: AtomicU8 = AtomicU8::new(0);

extern "C" fn handles(_: usize) {
    HANDLED.fetch_add(1, SeqCst);
    sigreturn();
}

/// Sends a signal while the main thread waits for a byte, and then asks for that. The handler runs only when the byte is there.
fn send() {
    settle();
    assert_eq!(kill(getpid() as usize, SIGUSR1), 0);
    settle();
    assert_eq!(HANDLED.load(SeqCst), 0);
    println!("the last one, for a thread that has to handle a signal first: ");
    exit(0)
}

/// Has no standard input: its process has closed it.
fn deaf() {
    assert_eq!(read(0, &mut [0]), -1);
    exit(0)
}

#[no_mangle]
pub fn main() -> i32 {
    // Nothing is there, and then one byte is, until it is read. A read that fails takes none: into memory that is not the program's, of two bytes, or
    // from a descriptor that is not standard input.
    assert_eq!(key_pressed(), 0);
    println!("one letter: ");
    while key_pressed() == 0 {
        yield_();
    }
    assert_eq!(key_pressed(), 1);
    // SAFETY: no Rust code reads or writes through the slice; the kernel, which gets its address, refuses it.
    assert_eq!(read(0, unsafe { core::slice::from_raw_parts_mut(0x1000_0000 as *mut u8, 1) }), -1);
    let mut two = [7; 2];
    assert_eq!(read(0, &mut two), -1);
    assert_eq!(two, [7; 2]);
    assert_eq!(read(1, &mut [0]), -1);
    assert_eq!(read(9, &mut [0]), -1);
    assert_eq!(key_pressed(), 1);
    assert_eq!(key(), b'a');
    assert_eq!(key_pressed(), 0);

    // A thousand bytes come while nobody reads. The kernel keeps 128 of them, and this program still computes; then it reads them all.
    println!("numbers, for nobody: ");
    assert!(compute(500) > 0);
    println!("nobody read, and the program went on");
    numbers();

    // They come while the program waits for the first.
    println!("numbers, for one that waits: ");
    numbers();

    // Every process waits for the console. The kernel idles, and goes on when something comes. Two of them read, and each byte goes to one of them,
    // in the order in which they came.
    let mut ends = [0; 2];
    assert_eq!(pipe(&mut ends), 0);
    for _ in 0..2 {
        if fork() == 0 {
            let mut next = 0;
            for _ in 0..100 {
                let byte = key();
                assert!(byte >= next);
                next = byte + 1;
                assert_eq!(write(ends[1], &[byte]), 1);
            }
            exit(0);
        }
    }
    assert_eq!(close(ends[1]), 0);
    sleep_blocking(50);
    println!("after a while, a zero and the bytes from 32 to 230: ");
    let mut seen = [false; 256];
    let mut byte = [0];
    while read(ends[0], &mut byte) == 1 {
        assert!(!seen[byte[0] as usize]);
        seen[byte[0] as usize] = true;
    }
    assert!((0..256).all(|b| seen[b] == (b == 0 || (32..231).contains(&b))));
    for _ in 0..2 {
        let mut code = -1;
        assert!(wait(&mut code) > 0);
        assert_eq!(code, 0);
    }

    // A thread that is not the main one reads through the descriptors of its own process, not of this one, whose standard input is open.
    if fork() == 0 {
        assert_eq!(close(0), 0);
        assert_eq!(waittid(thread_create(deaf as usize, 0) as usize), 0);
        exit(0);
    }
    let mut code = -1;
    assert!(wait(&mut code) > 0);
    assert_eq!(code, 0);

    // A process is killed while it waits for a byte. The next one is for who reads next.
    assert_eq!(pipe(&mut ends), 0);
    let child = fork();
    if child == 0 {
        assert_eq!(write(ends[1], &[1]), 1);
        key();
        exit(0);
    }
    assert_eq!(read(ends[0], &mut byte), 1);
    settle();
    assert_eq!(kill(child as usize, SIGKILL), 0);
    assert_eq!(wait(&mut code), child);
    assert_eq!(code, -9);
    println!("one letter, which the child that waited does not get: ");
    assert_eq!(key(), b'y');

    // One thread waits, and another of the same process runs: it asks for the byte.
    let other = thread_create(ask as usize, 0) as usize;
    WAITS.store(true, SeqCst);
    // SAFETY: only the kernel writes through the slice.
    assert_eq!(read(0, unsafe { core::slice::from_raw_parts_mut(BYTE.as_ptr(), 1) }), 1);
    assert_eq!(BYTE.load(SeqCst), b'z');
    READ.store(true, SeqCst);
    assert_eq!(waittid(other), 0);
    assert_eq!(sigaction(SIGUSR1, Some(&SignalAction { handler: handles as usize, mask: SignalFlags::empty() }), Some(&mut SignalAction::default())), 0);
    let other = thread_create(send as usize, 0) as usize;
    assert_eq!(key(), b'x');
    assert_eq!(HANDLED.load(SeqCst), 1);
    assert_eq!(waittid(other), 0);
    println!("the console is heard as it should be");
    0
}
