//! What the reference tests leave out of enable_deadlock_detect: the switch, what counts as waiting for ever, and whose permits are whose.
//! scripts/run-qemu.sh starts this as the initial process.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{exit, fork, sleep_blocking, thread_create, wait, waittid};

const WAITTID: usize = 462;
const MUTEX_CREATE: usize = 463;
const MUTEX_LOCK: usize = 464;
const MUTEX_UNLOCK: usize = 466;
const SEMAPHORE_CREATE: usize = 467;
const SEMAPHORE_UP: usize = 468;
const ENABLE_DEADLOCK_DETECT: usize = 469;
const SEMAPHORE_DOWN: usize = 470;
const CONDVAR_CREATE: usize = 471;
const CONDVAR_SIGNAL: usize = 472;
const CONDVAR_WAIT: usize = 473;
const DEADLOCK: isize = -0xdead;

/// One system call. The library drops what some of them return.
fn call(id: usize, a0: usize, a1: usize) -> isize {
    let answer: isize;
    // SAFETY: the calls made here change no memory, and no register but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a7") id) };
    answer
}

/// Starts thread `n` on `body`, and gives it time to wait.
fn start(n: usize, body: fn(usize) -> !) {
    assert_eq!(thread_create(body as usize, n), n as isize);
    sleep_blocking(30);
}

/// Runs `body` in a child, whose exit code says that it came to its end.
fn in_child(body: fn()) {
    let pid = fork();
    if pid == 0 {
        body();
        exit(7);
    }
    let mut code = 0;
    assert_eq!(wait(&mut code), pid);
    assert_eq!(code, 7);
}

/// A process starts with the search off, and leaves nothing of it to the next one.
fn switch() {
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), -1);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 2, 0), -1);
    assert_eq!(call(MUTEX_LOCK, 0, 0), -1);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), DEADLOCK);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, usize::MAX, 0), -1);
    assert_eq!(call(MUTEX_LOCK, 0, 0), DEADLOCK);
    // The call that was refused has changed nothing. What has not been created is still refused with -1.
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 1, 0), -1);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), -1);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), -1);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
}

/// Two threads take two mutexes in opposite orders: the second to ask for its second one is refused, and the first gets both.
fn cycle() {
    fn other(n: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 1, 0), 0);
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        sleep_blocking(30);
        assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
        assert_eq!(call(MUTEX_UNLOCK, 1, 0), 0);
        exit(n as i32)
    }
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(MUTEX_CREATE, 1, 0), 1);
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    start(1, other);
    assert_eq!(call(MUTEX_LOCK, 1, 0), DEADLOCK);
    assert_eq!(call(MUTEX_UNLOCK, 0, 0), 0);
    // The other thread has both now and sleeps, so it is no deadlock to wait for it.
    assert_eq!(call(MUTEX_LOCK, 1, 0), 0);
    assert_eq!(waittid(1), 1);
}

/// A permit is counted for the thread that gets it: also if it goes to one that waits, and also while the search is off.
fn permits() {
    fn borrows(n: usize) -> ! {
        assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
        sleep_blocking(60);
        assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
        exit(n as i32)
    }
    fn gives(n: usize) -> ! {
        assert_eq!(call(SEMAPHORE_UP, 1, 0), 0);
        sleep_blocking(100);
        exit(n as i32)
    }
    assert_eq!(call(SEMAPHORE_CREATE, 1, 0), 0);
    start(1, borrows);
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
    // Whoever has the permit sleeps, so it will come back.
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), DEADLOCK);
    start(2, borrows);
    assert_eq!(call(SEMAPHORE_UP, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    assert_eq!(waittid(1), 1);
    assert_eq!(waittid(2), 2);
    // A thread that gives a permit without having got one still has none, so nobody but the caller has the one that it takes.
    assert_eq!(call(SEMAPHORE_CREATE, 0, 0), 1);
    start(1, gives);
    assert_eq!(call(SEMAPHORE_DOWN, 1, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 1, 0), DEADLOCK);
    assert_eq!(waittid(1), 1);
    // An empty semaphore from which nobody has a permit is taken for one that stays empty.
    assert_eq!(call(SEMAPHORE_CREATE, 0, 0), 2);
    assert_eq!(call(SEMAPHORE_DOWN, 2, 0), DEADLOCK);
    assert_eq!(call(SEMAPHORE_UP, 2, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 2, 0), 0);
}

/// A thread that a signal has reached waits for its mutex without having asked for it. No call is refused for that, but one that comes later
/// sees it. A deadlock of others is none of the caller's.
fn signals() {
    fn waits(n: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 1, 0), 0);
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        assert_eq!(call(CONDVAR_WAIT, 0, 0), 0);
        exit(n as i32)
    }
    fn locks(n: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        assert_eq!(call(MUTEX_LOCK, 1, 0), 0);
        exit(n as i32)
    }
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
    for n in 0..3 {
        assert_eq!(call(MUTEX_CREATE, 1, 0), n);
    }
    assert_eq!(call(CONDVAR_CREATE, 0, 0), 0);
    start(1, waits);
    // Thread 2 waits for what thread 1 has, which a signal may still wake.
    start(2, locks);
    assert_eq!(call(CONDVAR_SIGNAL, 0, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), DEADLOCK);
    assert_eq!(call(MUTEX_LOCK, 1, 0), DEADLOCK);
    assert_eq!(call(MUTEX_LOCK, 2, 0), 0);
    assert_eq!(call(WAITTID, 1, 0), -2);
    assert_eq!(call(WAITTID, 2, 0), -2);
}

/// What a thread that has exited had taken, nobody gives back. The next thread in its entry has none of it.
fn gone() {
    fn takes(n: usize) -> ! {
        assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
        assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
        exit(n as i32)
    }
    fn sleeps(n: usize) -> ! {
        sleep_blocking(100);
        exit(n as i32)
    }
    assert_eq!(call(ENABLE_DEADLOCK_DETECT, 1, 0), 0);
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(SEMAPHORE_CREATE, 1, 0), 0);
    start(1, takes);
    assert_eq!(waittid(1), 1);
    start(1, sleeps);
    assert_eq!(call(MUTEX_LOCK, 0, 0), DEADLOCK);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), DEADLOCK);
    assert_eq!(call(WAITTID, 1, 0), -2);
}

#[no_mangle]
fn main() -> i32 {
    // Twice, so that the second round gets the entries that the first one left.
    for _ in 0..2 {
        in_child(switch);
        in_child(cycle);
        in_child(permits);
        in_child(signals);
        in_child(gone);
    }
    println!("deadlock calls test passed!");
    0
}
