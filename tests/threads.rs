//! What the reference tests leave out of thread_create, waittid and gettid, and of exit, fork and exec with threads.
//! scripts/run-qemu.sh starts this as the initial process.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{exit, fork, get_time, getpid, gettid, sleep_blocking, thread_create, wait, waittid, yield_};

const FORK: usize = 220;
const EXEC: usize = 221;
const WAITTID: usize = 462;

/// One system call, without the library's loops.
fn call(id: usize, a0: usize) -> isize {
    let answer: isize;
    // SAFETY: the calls made here change no memory that Rust knows of, and no register but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") 0, in("a7") id) };
    answer
}

/// Exits with its argument, once `GO` lets it.
static GO: AtomicUsize = AtomicUsize::new(0);
fn returns(code: usize) -> ! {
    while GO.load(SeqCst) == 0 {
        yield_();
    }
    exit(code as i32)
}

/// Keeps values in registers and on its stack while others run and the timer interrupts, and checks them.
fn keeps(seed: usize) -> ! {
    let mine = gettid();
    let stack = [seed; 64];
    let (mut a, mut b) = (seed, 1usize);
    for round in 0..200 {
        for _ in 0..200 {
            a = a.wrapping_mul(6364136223846793005).wrapping_add(1);
            b = b.wrapping_mul(a | 1);
        }
        if round % 8 == 0 {
            yield_();
        }
    }
    let (mut c, mut d) = (seed, 1usize);
    for _ in 0..200 * 200 {
        c = c.wrapping_mul(6364136223846793005).wrapping_add(1);
        d = d.wrapping_mul(c | 1);
    }
    let same = a == c && b == d && stack.iter().all(|x| *x == seed) && gettid() == mine;
    exit(if same { 100 + mine as i32 } else { 1 })
}

fn sleeps(ms: usize) -> ! {
    sleep_blocking(ms);
    exit(0)
}

fn faults(_: usize) -> ! {
    // SAFETY: none: the address is not mapped, and the store is to end the process.
    unsafe { (8 as *mut u8).write_volatile(1) };
    exit(0)
}

/// Runs `body` in a child, and returns what the child exits with.
fn in_child(body: fn() -> i32) -> i32 {
    let pid = fork();
    if pid == 0 {
        exit(body());
    }
    let mut code = 0;
    assert_eq!(wait(&mut code), pid);
    code
}

fn numbers() -> i32 {
    // Each process counts its own threads from 1, and gives a number again once it has waited for the thread.
    GO.store(0, SeqCst);
    assert_eq!(gettid(), 0);
    for n in 1..4 {
        assert_eq!(thread_create(returns as usize, 10 * n as usize), n);
    }
    assert_eq!(call(WAITTID, 2), -2);
    assert_eq!(call(WAITTID, 0), -1);
    assert_eq!(call(WAITTID, 4), -1);
    GO.store(1, SeqCst);
    assert_eq!(waittid(2), 20);
    assert_eq!(call(WAITTID, 2), -1);
    assert_eq!(thread_create(returns as usize, -5isize as usize), 2);
    assert_eq!(waittid(2), -5);
    assert_eq!(waittid(1), 10);
    assert_eq!(waittid(3), 30);
    0
}

fn many() -> i32 {
    // 64 threads beside the main one, and no more.
    for n in 1..65 {
        assert_eq!(thread_create(keeps as usize, n as usize * 7919), n);
    }
    assert_eq!(thread_create(keeps as usize, 0), -1);
    for n in 1..65 {
        assert_eq!(waittid(n as usize), 100 + n);
    }
    0
}

fn crowd() -> i32 {
    // With another thread there, even one that has exited, fork and exec fail and change nothing.
    let pid = getpid();
    assert_eq!(thread_create(sleeps as usize, 50), 1);
    assert_eq!(call(FORK, 0), -1);
    assert_eq!(call(EXEC, b"ch5b_exit\0".as_ptr() as usize), -1);
    sleep_blocking(100);
    assert_eq!(call(FORK, 0), -1);
    assert_eq!(waittid(1), 0);
    assert_eq!(getpid(), pid);
    in_child(|| 9)
}

fn leaves_sleeper() -> i32 {
    assert_eq!(thread_create(sleeps as usize, 1_000_000), 1);
    assert_eq!(thread_create(sleeps as usize, 1_000_000), 2);
    sleep_blocking(20);
    7
}

fn dies_by_thread() -> i32 {
    assert_eq!(thread_create(faults as usize, 0), 1);
    sleep_blocking(1_000_000);
    0
}

/// The main thread sleeps while another one works.
fn works_on() -> i32 {
    static DONE: AtomicUsize = AtomicUsize::new(0);
    fn work(_: usize) -> ! {
        let until = get_time() + 60;
        while get_time() < until {}
        DONE.store(1, SeqCst);
        exit(3)
    }
    DONE.store(0, SeqCst);
    assert_eq!(thread_create(work as usize, 0), 1);
    let start = get_time();
    sleep_blocking(200);
    assert!(get_time() - start + 1 >= 200);
    assert_eq!(DONE.load(SeqCst), 1);
    assert_eq!(waittid(1), 3);
    0
}

#[no_mangle]
fn main() -> i32 {
    // Twice, so that the second round gets the entries that the first one left.
    for _ in 0..2 {
        assert_eq!(in_child(numbers), 0);
        assert_eq!(in_child(leaves_sleeper), 7);
        assert_eq!(in_child(many), 0);
        assert_eq!(in_child(crowd), 9);
        assert_eq!(in_child(dies_by_thread), -11);
        assert_eq!(in_child(works_on), 0);
    }
    assert_eq!(numbers(), 0);
    println!("thread calls test passed!");
    0
}
