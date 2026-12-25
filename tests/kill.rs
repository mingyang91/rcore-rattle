//! What kill does, to whom, and what it leaves. `scripts/run-qemu.sh` starts this as the initial process. It says that all was as it should be; a
//! check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use user_lib::{
    close, exit, fork, getpid, kill, mmap, pipe, read, sleep_blocking, thread_create, wait, waittid, write, SIGABRT, SIGFPE, SIGILL, SIGINT,
    SIGKILL, SIGSEGV,
};

const KILL: usize = 129;
const WAITPID: usize = 260;
const MUTEX_CREATE: usize = 463;
const MUTEX_LOCK: usize = 464;
const SEMAPHORE_CREATE: usize = 467;
const SEMAPHORE_DOWN: usize = 470;
const CONDVAR_CREATE: usize = 471;
const CONDVAR_WAIT: usize = 473;
const DETECT: usize = 469;

/// One system call. The library drops what some of them return, and its waitpid waits.
fn call(id: usize, a0: usize, a1: usize) -> isize {
    let answer: isize;
    // SAFETY: of the calls made here only waitpid changes memory, the exit code that a1 points to.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a7") id) };
    answer
}

/// Kills the child, which must have ended when kill returns, with the code that goes with the signal.
fn kills(child: usize, signal: i32) {
    let mut code = 1;
    assert_eq!(call(WAITPID, child, &mut code as *mut i32 as usize), -2);
    assert_eq!(kill(child, signal), 0);
    assert_eq!(call(WAITPID, child, &mut code as *mut i32 as usize), child as isize);
    assert_eq!(code, -signal);
    // Nobody has the pid any more.
    assert_eq!(kill(child, signal), -1);
}

fn ends() -> (usize, usize) {
    let mut fds = [0; 2];
    assert_eq!(pipe(&mut fds), 0);
    (fds[0], fds[1])
}

/// A child that does `body`, which does not return. It is given a pipe to say that it has begun, and the parent goes on then.
fn starts(body: impl FnOnce(usize)) -> usize {
    let (from, to) = ends();
    let child = fork();
    if child == 0 {
        assert_eq!(close(from), 0);
        body(to);
        panic!("what waits for ever returned");
    }
    assert_eq!(close(to), 0);
    assert_eq!(read(from, &mut [0]), 1);
    assert_eq!(close(from), 0);
    // Time enough to begin the call that waits.
    sleep_blocking(30);
    child as usize
}

fn begun(to: usize) {
    assert_eq!(write(to, &[1]), 1);
}

fn spins(_: usize) -> ! {
    loop {}
}

static HELD: AtomicBool = AtomicBool::new(false);
fn holds(_: usize) -> ! {
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    HELD.store(true, SeqCst);
    spins(0)
}

fn waits_for_lock(_: usize) -> ! {
    call(MUTEX_LOCK, 0, 0);
    panic!("the mutex is not free")
}

/// Waits in one of the ways that there are, by its main thread.
fn waits(way: usize, to: usize) {
    match way {
        0 => {
            begun(to);
            spins(0)
        }
        1 => {
            begun(to);
            sleep_blocking(1 << 30);
        }
        2 => {
            assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
            HELD.store(false, SeqCst);
            assert!(thread_create(holds as usize, 0) > 0);
            while !HELD.load(SeqCst) {}
            begun(to);
            call(MUTEX_LOCK, 0, 0);
        }
        3 => {
            assert_eq!(call(SEMAPHORE_CREATE, 0, 0), 0);
            begun(to);
            call(SEMAPHORE_DOWN, 0, 0);
        }
        4 => {
            assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
            assert_eq!(call(CONDVAR_CREATE, 0, 0), 0);
            assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
            begun(to);
            call(CONDVAR_WAIT, 0, 0);
        }
        5 => {
            let (from, _to) = ends();
            begun(to);
            read(from, &mut [0]);
        }
        _ => {
            let (_from, full) = ends();
            assert_eq!(write(full, &[7; 512]), 512);
            begun(to);
            loop {
                assert!(write(full, &[7; 512]) > 0);
            }
        }
    }
}

fn sleeps(_: usize) -> ! {
    sleep_blocking(1 << 30);
    panic!("it is not yet time")
}

fn waits_for_byte(from: usize) -> ! {
    read(from, &mut [0]);
    panic!("nobody wrote")
}

/// A process with a thread that holds a mutex and has a permit and sleeps, and others that wait for the mutex, spin, sleep and wait for a pipe, all
/// while deadlocks are looked for.
fn busy(to: usize) {
    assert_eq!(call(DETECT, 1, 0), 0);
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(SEMAPHORE_CREATE, 2, 0), 0);
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    assert!(thread_create(waits_for_lock as usize, 0) > 0);
    assert!(thread_create(spins as usize, 0) > 0);
    assert!(thread_create(sleeps as usize, 0) > 0);
    let (from, _to) = ends();
    assert!(thread_create(waits_for_byte as usize, from) > 0);
    begun(to);
    sleep_blocking(1 << 30);
}

/// Whoever gets the entry of a process that was killed finds nothing of what that one had.
fn fresh() {
    assert_eq!(call(MUTEX_CREATE, 1, 0), 0);
    assert_eq!(call(SEMAPHORE_CREATE, 1, 0), 0);
    // Nothing looks for deadlocks: this one would be found.
    assert_eq!(call(MUTEX_LOCK, 0, 0), 0);
    assert_eq!(call(SEMAPHORE_DOWN, 0, 0), 0);
    assert_eq!(thread_create(spins as usize, 0), 1);
    assert_eq!(call(462, 1, 0), -2);
}

fn refusals() {
    // The initial process, which is this one, may not be killed, by itself or by a child.
    assert_eq!(getpid(), 1);
    assert_eq!(kill(1, SIGKILL), -1);
    let child = fork();
    if child == 0 {
        exit(kill(1, SIGKILL) as i32);
    }
    let mut code = 1;
    assert_eq!(wait(&mut code), child);
    assert_eq!(code, -1);
    // No process has these pids.
    for pid in [0, child as usize, 1 << 20, usize::MAX] {
        assert_eq!(kill(pid, SIGKILL), -1);
    }
    // A zombie keeps the code that it ended with.
    let child = fork();
    if child == 0 {
        exit(5);
    }
    sleep_blocking(50);
    assert_eq!(kill(child as usize, SIGKILL), -1);
    assert_eq!(wait(&mut code), child);
    assert_eq!(code, 5);
    // The other signals end nobody, and neither does a mask of signals. The kernel reads the low half of the register: the signal is an i32.
    let child = starts(|to| waits(0, to));
    for signal in [0, 1, 3, 5, 7, 10, 12, 15, 32 + 9, 1 << 9, -9, i32::MIN] {
        assert_eq!(kill(child, signal), -1);
    }
    // The pid is the whole register.
    assert_eq!(kill(1 << 32 | child, SIGKILL), -1);
    assert_eq!(call(KILL, child, 1 << 32 | 9), 0);
    assert_eq!(wait(&mut code), child as isize);
    assert_eq!(code, -9);
}

/// Runs `body` in a child, and returns what the child exits with.
fn in_child(body: fn()) -> i32 {
    let pid = fork();
    if pid == 0 {
        body();
        exit(0);
    }
    let mut code = 1;
    assert_eq!(wait(&mut code), pid);
    code
}

fn itself(signal: usize) -> ! {
    let answer = kill(getpid() as usize, signal as i32);
    println!("kill came back to its victim with {}", answer);
    exit(1)
}

static ANSWER: AtomicIsize = AtomicIsize::new(-100);
fn reads(from: usize) -> ! {
    ANSWER.store(read(from, &mut [0]), SeqCst);
    exit(0)
}
fn writes(to: usize) -> ! {
    ANSWER.store(write(to, &[1]), SeqCst);
    exit(0)
}

/// A thread that waits for the other end of a pipe goes on when the process that has the only one is killed.
fn other_end() {
    for writer in [true, false] {
        let (from, to) = ends();
        let (mine, other) = if writer { (from, to) } else { (to, from) };
        let child = starts(|to| waits(1, to));
        assert_eq!(close(other), 0);
        if !writer {
            assert_eq!(write(to, &[7; 4096]), 4096);
        }
        ANSWER.store(-100, SeqCst);
        let thread = thread_create(if writer { reads } else { writes } as usize, mine) as usize;
        sleep_blocking(30);
        assert_eq!(ANSWER.load(SeqCst), -100);
        kills(child, SIGINT);
        assert_eq!(waittid(thread), 0);
        assert_eq!(ANSWER.load(SeqCst), if writer { 0 } else { -1 });
        assert_eq!(close(mine), 0);
    }
}

/// A process may kill its parent. The initial process, this one, gets the child then.
fn orphan() {
    let mut code = 1;
    let parent = fork();
    if parent == 0 {
        let me = getpid() as usize;
        if fork() == 0 {
            exit(kill(me, SIGABRT) as i32 + 11);
        }
        spins(0);
    }
    let mut left = 2;
    while left > 0 {
        let pid = wait(&mut code);
        assert!(pid > 0);
        assert_eq!(code, if pid == parent { -SIGABRT } else { 11 });
        left -= 1;
    }
}

/// As many processes as there may be, each of which can be killed, wherever it is in the table.
fn crowd() {
    let mut children = [0; 127];
    for child in children.iter_mut() {
        *child = fork();
        if *child == 0 {
            sleep_blocking(1 << 30);
        }
        assert!(*child > 0);
    }
    assert_eq!(fork(), -1);
    for child in children {
        kills(child as usize, SIGKILL);
    }
}

/// The process that began just before the one that is killed goes on.
fn neighbour() {
    let spared = fork();
    if spared == 0 {
        sleep_blocking(100);
        exit(3);
    }
    kills(starts(|to| waits(1, to)), SIGKILL);
    let mut code = 1;
    assert_eq!(wait(&mut code), spared);
    assert_eq!(code, 3);
}

fn killer(child: usize) -> ! {
    ANSWER.store(kill(child, SIGFPE), SeqCst);
    exit(4)
}

/// A thread that is not the main one kills another process, gets 0 and goes on.
fn by_thread() {
    let child = starts(|to| waits(0, to));
    let mut code = 1;
    ANSWER.store(-100, SeqCst);
    let thread = thread_create(killer as usize, child) as usize;
    assert_eq!(waittid(thread), 4);
    assert_eq!(ANSWER.load(SeqCst), 0);
    assert_eq!(wait(&mut code), child as isize);
    assert_eq!(code, -SIGFPE);
}

/// The children of a process that is killed go on, and the initial process, this one, gets them.
fn grandchildren() {
    let parent = starts(|to| {
        for code in [21, 22] {
            if fork() == 0 {
                sleep_blocking(100);
                exit(code);
            }
        }
        waits(1, to);
    });
    kills(parent, SIGKILL);
    let mut code = 1;
    let mut sum = 0;
    for _ in 0..2 {
        assert!(wait(&mut code) > 0);
        sum += code;
    }
    assert_eq!(sum, 43);
    assert_eq!(call(WAITPID, usize::MAX, &mut code as *mut i32 as usize), -1);
}

#[no_mangle]
fn main() -> i32 {
    refusals();
    crowd();
    neighbour();
    by_thread();
    grandchildren();
    // Each way to wait, twice, so that the second round gets the entries that the first one left.
    for _ in 0..2 {
        for (way, signal) in [SIGINT, SIGILL, SIGABRT, SIGFPE, SIGKILL, SIGSEGV, SIGINT].iter().enumerate() {
            kills(starts(|to| waits(way, to)), *signal);
        }
        kills(starts(busy), SIGKILL);
        assert_eq!(in_child(fresh), 0);
    }
    // A process that kills itself ends, whichever of its threads calls.
    assert_eq!(in_child(|| itself(6)), -6);
    assert_eq!(
        in_child(|| {
            assert!(thread_create(itself as usize, 8) > 0);
            spins(0)
        }),
        -8
    );
    // An instruction that is none ends a process with the code of ILL. tests/threads.rs has one that ends with that of SEGV.
    // SAFETY: none: the kernel is to end the process.
    assert_eq!(in_child(|| unsafe { core::arch::asm!("unimp") }), -SIGILL);
    other_end();
    orphan();
    // The memory comes back: that of 40 processes with 4 MiB each does not fit into the 128 MiB of the machine.
    for _ in 0..40 {
        kills(
            starts(|to| {
                assert_eq!(mmap(0x1000_0000, 4 << 20, 3), 0);
                begun(to);
                spins(0);
            }),
            SIGKILL,
        );
    }
    println!("kill does what it should!");
    0
}
