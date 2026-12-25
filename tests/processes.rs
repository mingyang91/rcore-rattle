//! As many processes as there may be, 128 with the initial one, and as many threads: another fork fails, and the processes in the second half of the
//! table can do what the first ones can. Each has a thread beside its main one, a file, a pipe, and as many mutexes, semaphores and condition variables as
//! there may be, all at once, and finds nothing of another's. Its other thread ends with a mutex that it does not give up. When a process is gone there is room for one again. `scripts/run-qemu.sh` starts this as the
//! initial process. A check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{
    close, condvar_create, condvar_signal, condvar_wait, enable_deadlock_detect, exit, fork, getpid, gettid, kill, mutex_blocking_create, mutex_lock, mutex_unlock, open, pipe, read,
    semaphore_create, semaphore_down, semaphore_up, spawn, thread_create, unlink, wait, waitpid, waittid, write, yield_, OpenFlags, SIGKILL,
};

/// The entries of the process table, of which the initial process has the first. A new process gets the first that is free.
const ENTRIES: usize = 128;
/// The processes from this entry on have a thread each, which are all threads that there may be beside the main ones.
const LATE: usize = 64;
/// The last of the eight mutexes, semaphores and condition variables that a process may have.
const LAST: usize = 7;
const ROUNDS: usize = 20;
const DEADLOCK: isize = -0xdead;

fn ends() -> (usize, usize) {
    let mut fds = [0; 2];
    // There are 16 pipes for all.
    while pipe(&mut fds) != 0 {
        yield_();
    }
    (fds[0], fds[1])
}

/// Waits until nobody can write to the pipe any more.
fn passes(gate: (usize, usize)) {
    assert_eq!(read(gate.0, &mut [0]), 0);
}

/// A number that takes a while to work out from `seed`, with other threads running in between if `slowly`.
fn mix(seed: usize, slowly: bool) -> usize {
    let mut a = seed;
    for i in 0..4000 {
        a = a.wrapping_mul(6364136223846793005).wrapping_add(i);
        if slowly && i % 400 == 0 {
            yield_();
        }
    }
    a
}

/// What the two threads of a process count together: here while they have the semaphore's permit, and there while they have the mutex. A count is
/// lost if both threads are between the load and the store.
static HERE: AtomicUsize = AtomicUsize::new(0);
static THERE: AtomicUsize = AtomicUsize::new(0);
fn counts() {
    for round in 0..ROUNDS {
        let mutex = round % 2 == 0;
        assert_eq!(if mutex { mutex_lock(LAST) } else { semaphore_down(LAST) }, 0);
        let count = if mutex { &THERE } else { &HERE };
        let seen = count.load(SeqCst);
        yield_();
        count.store(seen + 1, SeqCst);
        if mutex { mutex_unlock(LAST) } else { semaphore_up(LAST) }
    }
}

/// What `mutex_unlock` of the library drops: -1 if the caller does not hold the mutex.
fn unlock(id: usize) -> isize {
    let answer: isize;
    // SAFETY: the call changes no memory, and no register but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") id => answer, in("a7") 466) };
    answer
}

/// How far the two threads are with the condition variable: the other thread waits, and the main one has woken it.
static WAITS: AtomicUsize = AtomicUsize::new(0);
static WOKEN: AtomicUsize = AtomicUsize::new(0);
fn sleeps() {
    assert_eq!(mutex_lock(LAST), 0);
    WAITS.store(1, SeqCst);
    while WOKEN.load(SeqCst) == 0 {
        condvar_wait(LAST, LAST);
    }
    // It has the mutex again.
    assert_eq!(unlock(LAST), 0);
}
fn wakes() {
    loop {
        assert_eq!(mutex_lock(LAST), 0);
        // The other thread has given up the mutex since, so it waits.
        if WAITS.load(SeqCst) == 1 {
            break;
        }
        assert_eq!(unlock(LAST), 0);
        yield_();
    }
    WOKEN.store(1, SeqCst);
    condvar_signal(LAST);
    assert_eq!(unlock(LAST), 0);
}

/// Comes after a thread that has ended with the last mutex. Nobody has that now: not this thread either, whichever entry it got.
fn follows(n: usize) -> ! {
    assert_eq!((gettid(), unlock(LAST), mutex_lock(LAST)), (1, -1, DEADLOCK));
    assert_eq!((mutex_lock(LAST - 1), unlock(LAST - 1)), (0, 0));
    exit(2000 + n as i32)
}

static PID: AtomicUsize = AtomicUsize::new(0);
static GO: AtomicUsize = AtomicUsize::new(0);
static PIPE: AtomicUsize = AtomicUsize::new(0);

/// The other thread of the process in entry `n`.
fn helps(n: usize) -> ! {
    while GO.load(SeqCst) == 0 {
        yield_();
    }
    assert_eq!((gettid(), getpid() as usize), (1, PID.load(SeqCst)));
    counts();
    assert_eq!(mix(n, true), mix(n, false));
    // More than the pipe holds, so one of the two waits for the other.
    let mut left = 5000;
    while left > 0 {
        let put = write(PIPE.load(SeqCst), &[n as u8; 5000][..left]);
        assert!(put > 0);
        left -= put as usize;
    }
    sleeps();
    assert_eq!(mutex_lock(LAST), 0);
    exit(1000 + n as i32)
}

/// Starts the other thread. It does nothing yet.
fn begins(n: usize) {
    PID.store(getpid() as usize, SeqCst);
    assert_eq!((gettid(), thread_create(helps as usize, n)), (0, 1));
}

/// The process in entry `n` does what it can beside its other thread.
fn works(n: usize) {
    let name = [b'p', b'0' + (n / 100) as u8, b'0' + (n / 10 % 10) as u8, b'0' + (n % 10) as u8, 0];
    let name = core::str::from_utf8(&name).unwrap();
    let bytes: [u8; 600] = core::array::from_fn(|i| (i * 7 + n) as u8);
    let fd = open(name, OpenFlags::CREATE | OpenFlags::RDWR) as usize;
    assert_eq!(write(fd, &bytes), 600);

    for id in 0..=LAST as isize {
        assert_eq!((mutex_blocking_create(), semaphore_create(1), condvar_create()), (id, id, id));
    }
    assert_eq!((mutex_blocking_create(), semaphore_create(1), condvar_create()), (-1, -1, -1));
    assert_eq!(enable_deadlock_detect(true), 0);
    let (from, to) = ends();
    PIPE.store(to, SeqCst);
    GO.store(1, SeqCst);
    counts();
    assert_eq!(mix(!n, true), mix(!n, false));
    let mut buffer = [0; 700];
    let mut left = 5000;
    while left > 0 {
        let got = read(from, &mut buffer) as usize;
        assert!(got > 0 && got <= left && buffer[..got].iter().all(|b| *b == n as u8));
        left -= got;
    }
    wakes();
    // The last mutex stays taken for good, for this thread and for the next one.
    assert_eq!((waittid(1), unlock(LAST), mutex_lock(LAST)), (1000 + n as isize, -1, DEADLOCK));
    assert_eq!((thread_create(follows as usize, n), waittid(1)), (1, 2000 + n as isize));
    assert_eq!((HERE.load(SeqCst), THERE.load(SeqCst)), (ROUNDS, ROUNDS));
    assert_eq!((close(from), close(to)), (0, 0));
    // It has the only permit, so nobody could wake it.
    assert_eq!((semaphore_down(LAST), semaphore_down(LAST)), (0, DEADLOCK));

    assert_eq!(close(fd), 0);
    let fd = open(name, OpenFlags::RDONLY) as usize;
    assert_eq!(read(fd, &mut buffer), 600);
    assert!(buffer[..600] == bytes);
    assert_eq!((close(fd), unlink(name)), (0, 0));
}

/// The bytes that the late processes send, one from each.
fn hears(fd: usize) {
    let mut heard = [false; ENTRIES];
    for _ in LATE..ENTRIES {
        let mut n = [0];
        assert_eq!(read(fd, &mut n), 1);
        assert!(n[0] as usize >= LATE && !core::mem::replace(&mut heard[n[0] as usize], true));
    }
}

fn full() {
    assert_eq!((fork(), spawn("ch2b_hello_world\0")), (-1, -1));
}

fn crowd() {
    let (start, last, told) = (ends(), ends(), ends());
    let mut pids = [0; ENTRIES];
    for n in 1..ENTRIES {
        pids[n] = fork();
        if pids[n] == 0 {
            assert_eq!((close(start.1), close(last.1)), (0, 0));
            if n >= LATE {
                begins(n);
                assert_eq!(write(told.1, &[n as u8]), 1);
                passes(start);
                works(n);
                assert_eq!(write(told.1, &[n as u8]), 1);
            }
            passes(last);
            exit(n as i32);
        }
        assert!(pids[n] > 0);
    }
    full();
    hears(told.0);
    // Every entry has a thread now, too.
    assert_eq!(thread_create(helps as usize, 0), -1);
    assert_eq!(close(start.1), 0);
    hears(told.0);
    full();

    // One that has ended keeps its entry until it has been waited for. Then a new one gets it.
    let gone = pids[100] as usize;
    assert_eq!(kill(gone, SIGKILL), 0);
    full();
    let mut code = 0;
    assert_eq!((waitpid(gone, &mut code), code), (gone as isize, -SIGKILL));
    pids[100] = fork();
    if pids[100] == 0 {
        assert_eq!(close(last.1), 0);
        begins(100);
        works(100);
        passes(last);
        exit(100);
    }
    assert!(pids[100] > 0);
    full();

    assert_eq!(close(last.1), 0);
    for n in 1..ENTRIES {
        assert_eq!((waitpid(pids[n] as usize, &mut code), code), (pids[n], n as i32));
    }
    assert_eq!(wait(&mut code), -1);
    assert_eq!((close(start.0), close(last.0), close(told.0), close(told.1)), (0, 0, 0, 0));
}

#[no_mangle]
pub fn main() -> i32 {
    // The second time every entry has had a process before.
    crowd();
    crowd();
    println!("the process table is as it should be");
    0
}
