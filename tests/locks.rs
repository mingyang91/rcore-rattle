//! What the reference tests leave out of mutexes, semaphores and condition variables: what the calls refuse, in which order threads are
//! served, and what becomes of it all when a thread or a process exits. scripts/run-qemu.sh starts this as the initial process.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{exit, fork, sleep_blocking, thread_create, wait, waittid};

const MUTEX_CREATE: usize = 463;
const MUTEX_LOCK: usize = 464;
const MUTEX_UNLOCK: usize = 466;
const SEMAPHORE_CREATE: usize = 467;
const SEMAPHORE_UP: usize = 468;
const SEMAPHORE_DOWN: usize = 470;
const CONDVAR_CREATE: usize = 471;
const CONDVAR_SIGNAL: usize = 472;
const CONDVAR_WAIT: usize = 473;

/// One system call. The library drops what some of them return.
fn call(id: usize, a0: usize, a1: usize) -> isize {
    let answer: isize;
    // SAFETY: the calls made here change no memory, and no register but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a7") id) };
    answer
}

/// The threads that have come this far, in their order: a decimal digit each.
static ORDER: AtomicUsize = AtomicUsize::new(0);
fn passes(digit: usize) {
    ORDER.fetch_update(SeqCst, SeqCst, |order| Some(order * 10 + digit)).unwrap();
}
fn order() -> usize {
    ORDER.swap(0, SeqCst)
}

/// Starts threads 1 to 3 on `body`, each once the one before has had time to wait.
fn three(body: fn(usize) -> !) {
    for n in 1..4 {
        assert_eq!(thread_create(body as usize, n), n as isize);
        sleep_blocking(30);
    }
}
fn collect() {
    for n in 1..4 {
        assert_eq!(waittid(n), n as isize);
    }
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

fn refusals() -> i32 {
    // Nothing is there before it is created, whatever another process has created.
    for id in [MUTEX_LOCK, MUTEX_UNLOCK, SEMAPHORE_UP, SEMAPHORE_DOWN, CONDVAR_SIGNAL, CONDVAR_WAIT] {
        assert_eq!(call(id, 0, 0), -1);
        assert_eq!(call(id, usize::MAX, usize::MAX), -1);
    }
    // Eight of each, and no more.
    assert_eq!(call(SEMAPHORE_CREATE, 1 << 63, 0), -1);
    for n in 0..8 {
        assert_eq!(call(MUTEX_CREATE, 0, 0), n);
        assert_eq!(call(SEMAPHORE_CREATE, n as usize, 0), n);
        assert_eq!(call(CONDVAR_CREATE, 0, 0), n);
    }
    for id in [MUTEX_CREATE, SEMAPHORE_CREATE, CONDVAR_CREATE] {
        assert_eq!(call(id, 0, 0), -1);
    }
    for id in [MUTEX_LOCK, MUTEX_UNLOCK, SEMAPHORE_UP, SEMAPHORE_DOWN, CONDVAR_SIGNAL, CONDVAR_WAIT] {
        assert_eq!(call(id, 8, 0), -1);
    }
    // A mutex is given up by the thread that has it, which takes it once.
    assert_eq!(call(MUTEX_UNLOCK, 7, 0), -1);
    assert_eq!(call(MUTEX_LOCK, 7, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 7, 0), -1);
    assert_eq!(call(MUTEX_UNLOCK, 7, 0), 0);
    assert_eq!(call(MUTEX_UNLOCK, 7, 0), -1);
    // Without the mutex, condvar_wait does not wait.
    assert_eq!(call(CONDVAR_WAIT, 0, 7), -1);
    assert_eq!(call(CONDVAR_WAIT, 0, 8), -1);
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    // A semaphore keeps its permits.
    for _ in 0..3 {
        assert_eq!(call(SEMAPHORE_DOWN, 3, 0), 0);
    }
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    // 465 is no call.
    assert_eq!(call(465, 0, 0), -1);
    0
}

fn full() -> i32 {
    assert_eq!(call(SEMAPHORE_CREATE, (1 << 63) - 2, 0), 0);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), -1);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    0
}

/// Those who wait are served in the order in which they came.
fn in_turn() -> i32 {
    fn locks(n: usize) -> ! {
        assert_eq!(call(MUTEX_UNLOCK, 0, 0), -1);
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        passes(n);
        assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
        exit(n as i32)
    }
    fn lowers(n: usize) -> ! {
        assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
        passes(n);
        exit(n as i32)
    }
    fn waits(n: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        assert_eq!(call(CONDVAR_WAIT, 0, 0), 0);
        passes(n);
        assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
        exit(n as i32)
    }
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(SEMAPHORE_CREATE, 0, 0), 0);
    assert_eq!(call(CONDVAR_CREATE, 0, 0), 0);

    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    three(locks);
    assert_eq!(order(), 0);
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
    // The mutex has gone to the first of them already.
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), -1);
    collect();
    assert_eq!(order(), 123);

    three(lowers);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    sleep_blocking(30);
    assert_eq!(order(), 1);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    collect();
    assert_eq!(order(), 23);

    three(waits);
    // One signal wakes one thread, if the mutex is free.
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    sleep_blocking(30);
    assert_eq!(order(), 1);
    // While the mutex is taken, those that were signalled wait for it, in their order.
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    sleep_blocking(30);
    assert_eq!(order(), 0);
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
    collect();
    assert_eq!(order(), 23);
    0
}

/// A mutex whose holder has exited stays taken, also for the next thread with the same number.
fn abandoned() -> i32 {
    fn takes(_: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        exit(1)
    }
    fn wants(_: usize) -> ! {
        assert_eq!(call(MUTEX_UNLOCK, 0, 0), -1);
        passes(1);
        call(MUTEX_LOCK, 0, 0);
        passes(2);
        exit(1)
    }
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(thread_create(takes as usize, 0), 1);
    assert_eq!(waittid(1), 1);
    assert_eq!(thread_create(wants as usize, 0), 1);
    sleep_blocking(50);
    assert_eq!(order(), 1);
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), -1);
    // The process ends with a thread that waits, and leaves nothing behind.
    7
}

#[no_mangle]
fn main() -> i32 {
    assert_eq!(call(MUTEX_CREATE, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    // Twice, so that the second round gets the entries that the first one left.
    for _ in 0..2 {
        assert_eq!(in_child(refusals), 0);
        assert_eq!(in_child(full), 0);
        assert_eq!(in_child(abandoned), 7);
        assert_eq!(in_child(in_turn), 0);
    }
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
    println!("lock calls test passed!");
    0
}
