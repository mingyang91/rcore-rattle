//! Signals that a process handles: when the handler runs, what it finds, and what the main thread has when it goes on. `scripts/run-qemu.sh` starts this as
//! the initial process. A check that fails panics. A child starts this program again to see what exec and spawn leave.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use user_lib::{
    close, condvar_create, condvar_signal, condvar_wait, exec, exit, fork, get_time, getpid, gettid, kill, mutex_blocking_create, mutex_lock, mutex_unlock,
    pipe, read, semaphore_create, semaphore_down, semaphore_up, sigaction, sleep_blocking, spawn, thread_create, wait, waittid, write, SignalAction,
    SignalFlags, SIGABRT, SIGALRM, SIGINT, SIGKILL, SIGSEGV, SIGTERM, SIGUSR1, SIGUSR2,
};

const ME: &str = "handlers\0";
const SIGACTION: usize = 134;
const SIGPROCMASK: usize = 135;
const SIGRETURN: usize = 139;
const MUNMAP: usize = 215;
const MMAP: usize = 222;
/// The greatest signal.
const LAST: i32 = 31;
/// Nothing is mapped here.
const NOWHERE: usize = 0x1000_0000;

/// One system call, with the whole registers.
fn call(id: usize, a0: usize, a1: usize, a2: usize) -> isize {
    let answer: isize;
    // SAFETY: of the calls made here sigaction changes the 8 bytes at a2, which are the caller's to give, and sigreturn returns only if it fails.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a2") a2, in("a7") id) };
    answer
}

fn hold(mask: usize) -> isize {
    call(SIGPROCMASK, mask, 0, 0)
}

fn bit(signal: i32) -> usize {
    1 << signal
}

fn me() -> usize {
    getpid() as usize
}

/// How many handlers have run since the last look, and for which signals.
static RUNS: AtomicUsize = AtomicUsize::new(0);
static SIGNALS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

/// Every handler begins with this. It is the main thread that runs it.
fn note(signal: usize) {
    assert_eq!(gettid(), 0);
    let run = RUNS.fetch_add(1, SeqCst);
    SIGNALS[run % 4].store(signal, SeqCst);
}

/// The handlers that have run were those of these signals, in this order.
fn ran(signals: &[i32]) {
    assert_eq!(RUNS.swap(0, SeqCst), signals.len());
    for (ran, signal) in SIGNALS.iter().zip(signals) {
        assert_eq!(ran.load(SeqCst), *signal as usize);
    }
}

fn goes_back() -> ! {
    call(SIGRETURN, 0, 0, 0);
    panic!("sigreturn failed");
}

extern "C" fn notes(signal: usize) -> ! {
    note(signal);
    goes_back()
}

/// Handles `signal` at `handler` from now on, or no more if that is 0. Returns where it did. The kernel leaves the masks that stand behind the addresses alone.
fn handles(signal: i32, handler: usize) -> usize {
    let new = SignalAction { handler, mask: SignalFlags::all() };
    let mut old = SignalAction { handler: 7, mask: SignalFlags::SIGHUP };
    assert_eq!(sigaction(signal, Some(&new), Some(&mut old)), 0);
    assert!(old.mask == SignalFlags::SIGHUP);
    old.handler
}

/// Runs `body` in a child, and returns what the child exits with.
fn in_child(body: impl FnOnce()) -> i32 {
    let pid = fork();
    if pid == 0 {
        body();
        exit(0);
    }
    ended(pid)
}

fn ended(child: isize) -> i32 {
    let mut code = 1;
    assert_eq!(wait(&mut code), child);
    code
}

// spins(cells, pid, signal) gives every register but sp a number of its own, sends the signal, and spins until a handler has written to the first cell. Then
// it stores each register in the cell of its number. wrecks is a handler that leaves nothing in any register. It counts in cell 32, and stores in cell 33 the
// a1 that it finds.
core::arch::global_asm!(
    r#"
    .text
    .globl spins
spins:
    addi sp, sp, -128
    sd x1, 0(sp)
    sd x3, 8(sp)
    sd x4, 16(sp)
    sd x8, 24(sp)
    sd x9, 32(sp)
    .irp r, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27
    sd x\r, (\r - 13) * 8(sp)
    .endr
    mv x31, x10
    mv x10, x11
    mv x11, x12
    .irp r, 1, 3, 4, 5, 6, 7, 8, 9, 12, 13, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30
    li x\r, 0x5a5a5a5a5a00 + \r
    .endr
    li x17, 129
    ecall
1:  ld x5, 0(x31)
    beqz x5, 1b
    .irp r, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    sd x\r, \r * 8(x31)
    .endr
    ld x1, 0(sp)
    ld x3, 8(sp)
    ld x4, 16(sp)
    ld x8, 24(sp)
    ld x9, 32(sp)
    .irp r, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27
    ld x\r, (\r - 13) * 8(sp)
    .endr
    addi sp, sp, 128
    ret

    .globl wrecks
wrecks:
    la x31, CELLS
    sd x10, 0(x31)
    sd x11, 264(x31)
    ld x5, 256(x31)
    addi x5, x5, 1
    sd x5, 256(x31)
    .irp r, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    li x\r, -\r
    .endr
    li x17, 139
    ecall
    unimp
"#
);

extern "C" {
    fn spins(cells: *const AtomicUsize, pid: usize, signal: usize);
    fn wrecks();
}

#[no_mangle]
static CELLS: [AtomicUsize; 34] = [const { AtomicUsize::new(0) }; 34];

/// Sends USR1 to `pid` and spins until a handler has run. The registers are then as they were, the answer of the call among them.
fn keeps_registers(pid: usize, answer: usize) {
    for cell in &CELLS {
        cell.store(0, SeqCst);
    }
    // SAFETY: it writes to the cells, and gives back every register that a function has to.
    unsafe { spins(CELLS.as_ptr(), pid, SIGUSR1 as usize) };
    for (register, cell) in CELLS.iter().enumerate().take(32).skip(1) {
        let holds = match register {
            2 => continue,
            5 | 11 => SIGUSR1 as usize,
            10 => answer,
            17 => 129,
            31 => CELLS.as_ptr() as usize,
            _ => 0x5a5a_5a5a_5a00 + register,
        };
        assert_eq!(cell.load(SeqCst), holds, "x{}", register);
    }
}

/// The main thread goes on with every register as it was: once when its own kill sends the signal, and once when another process does while it spins.
fn registers() {
    assert_eq!(handles(SIGUSR1, wrecks as usize), 0);
    for by_another in [false, true] {
        let parent = me();
        let mut sender = 0;
        if by_another {
            sender = fork();
            if sender == 0 {
                sleep_blocking(20);
                assert_eq!(kill(parent, SIGUSR1), 0);
                exit(0);
            }
        }
        if by_another {
            keeps_registers(1 << 20, usize::MAX);
        } else {
            keeps_registers(parent, 0);
        }
        assert_eq!(CELLS[32].load(SeqCst), 1);
        assert_eq!(CELLS[33].load(SeqCst), SIGUSR1 as usize);
        if by_another {
            assert_eq!(ended(sender), 0);
        }
    }
    assert_eq!(handles(SIGUSR1, 0), wrecks as usize);
}

const SPIN: usize = 0;
const SLEEP: usize = 1;
const LOCK: usize = 2;
const DOWN: usize = 3;
const COND: usize = 4;
const READ: usize = 5;
const WRITE: usize = 6;

/// What the two threads of `waits` share.
static MUTEX: AtomicUsize = AtomicUsize::new(0);
static SEMAPHORE: AtomicUsize = AtomicUsize::new(0);
static CONDVAR: AtomicUsize = AtomicUsize::new(0);
static FROM: AtomicUsize = AtomicUsize::new(0);
static TO: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static GIVEN: AtomicBool = AtomicBool::new(false);
static FULL: [u8; 4096] = [5; 4096];

/// Sends the main thread's process a signal while that thread waits, and only then gives it what it waits for.
fn sends(way: usize) -> ! {
    let mutex = MUTEX.load(SeqCst);
    if way == LOCK {
        mutex_lock(mutex);
    }
    READY.store(true, SeqCst);
    sleep_blocking(20);
    assert_eq!(RUNS.load(SeqCst), 0);
    assert_eq!(kill(me(), SIGUSR1), 0);
    sleep_blocking(20);
    // A signal wakes nobody, and this thread does not run the handler.
    assert!(way == SPIN || RUNS.load(SeqCst) == 0);
    GIVEN.store(true, SeqCst);
    match way {
        LOCK => mutex_unlock(mutex),
        DOWN => semaphore_up(SEMAPHORE.load(SeqCst)),
        COND => {
            mutex_lock(mutex);
            condvar_signal(CONDVAR.load(SeqCst));
            mutex_unlock(mutex);
        }
        READ => assert_eq!(write(TO.load(SeqCst), b"x"), 1),
        WRITE => assert_eq!(read(FROM.load(SeqCst), &mut [0; 4096]), 4096),
        _ => {}
    }
    exit(0)
}

/// A signal comes while the main thread computes, or waits for something. The handler runs once, when the thread goes on, and the call that waited does what
/// it would have done without.
fn waits() {
    handles(SIGUSR1, notes as usize);
    MUTEX.store(mutex_blocking_create() as usize, SeqCst);
    SEMAPHORE.store(semaphore_create(0) as usize, SeqCst);
    CONDVAR.store(condvar_create() as usize, SeqCst);
    let mut ends = [0; 2];
    assert_eq!(pipe(&mut ends), 0);
    let [from, to] = ends;
    FROM.store(from, SeqCst);
    TO.store(to, SeqCst);
    let mutex = MUTEX.load(SeqCst);
    for way in [SPIN, SLEEP, LOCK, DOWN, COND, READ, WRITE] {
        READY.store(false, SeqCst);
        GIVEN.store(false, SeqCst);
        if way == COND {
            mutex_lock(mutex);
        }
        if way == WRITE {
            assert_eq!(write(to, &FULL), 4096);
        }
        let other = thread_create(sends as usize, way);
        assert!(other > 0);
        while !READY.load(SeqCst) {}
        let start = get_time();
        match way {
            SPIN => while RUNS.load(SeqCst) == 0 {},
            SLEEP => {
                sleep_blocking(100);
                assert!(get_time() >= start + 100);
            }
            LOCK => assert_eq!(mutex_lock(mutex), 0),
            DOWN => assert_eq!(semaphore_down(SEMAPHORE.load(SeqCst)), 0),
            COND => condvar_wait(CONDVAR.load(SeqCst), mutex),
            READ => {
                let mut bytes = [0; 1];
                assert_eq!(read(from, &mut bytes), 1);
                assert_eq!(bytes, *b"x");
            }
            _ => assert_eq!(write(to, b"last"), 4),
        }
        ran(&[SIGUSR1]);
        assert!(way == SPIN || GIVEN.load(SeqCst));
        match way {
            LOCK | COND => mutex_unlock(mutex),
            WRITE => {
                let mut bytes = [0; 4];
                assert_eq!(read(from, &mut bytes), 4);
                assert_eq!(bytes, *b"last");
            }
            _ => {}
        }
        assert_eq!(waittid(other as usize), 0);
        ran(&[]);
    }
    assert_eq!(close(from), 0);
    assert_eq!(close(to), 0);
    handles(SIGUSR1, 0);
}

extern "C" fn sends_more(signal: usize) -> ! {
    note(signal);
    if signal == SIGUSR1 as usize {
        for more in [SIGTERM, SIGUSR2] {
            assert_eq!(kill(me(), more), 0);
        }
        sleep_blocking(5);
        assert_eq!(RUNS.load(SeqCst), 1);
    }
    goes_back()
}

/// While a handler runs others wait, and then the least signal comes first. One that is held back, or has no handler yet, waits until that changes; and the
/// call that changes it has its answer.
fn order() {
    for signal in [SIGUSR1, SIGUSR2, SIGTERM] {
        handles(signal, sends_more as usize);
    }
    assert_eq!(kill(me(), SIGUSR1), 0);
    ran(&[SIGUSR1, SIGUSR2, SIGTERM]);
    assert_eq!(hold(bit(SIGUSR2)), 0);
    assert_eq!(kill(me(), SIGUSR2), 0);
    assert_eq!(kill(me(), SIGUSR2), 0);
    sleep_blocking(5);
    ran(&[]);
    assert_eq!(kill(me(), SIGTERM), 0);
    ran(&[SIGTERM]);
    assert_eq!(hold(0), bit(SIGUSR2) as isize);
    ran(&[SIGUSR2]);
    assert_eq!(kill(me(), SIGALRM), 0);
    ran(&[]);
    assert_eq!(handles(SIGALRM, notes as usize), 0);
    ran(&[SIGALRM]);
    handles(LAST, notes as usize);
    assert_eq!(kill(me(), LAST), 0);
    ran(&[LAST]);
    for signal in [SIGUSR1, SIGUSR2, SIGTERM, SIGALRM, LAST] {
        handles(signal, 0);
    }
}

extern "C" fn undoes(signal: usize) -> ! {
    note(signal);
    assert_eq!(kill(me(), SIGINT), 0);
    handles(SIGINT, 0);
    println!("a signal that is no longer handled did not end the process");
    exit(1)
}

extern "C" fn stays(signal: usize) -> ! {
    note(signal);
    loop {}
}

/// A signal that would end the process does not if it is handled, and does again when it is not any more: at once if it pends, and is not held back.
fn lethal() {
    // The initial process handles INT, so others may send it.
    assert_eq!(kill(1, SIGINT), -1);
    handles(SIGINT, notes as usize);
    assert_eq!(kill(1, SIGINT), 0);
    ran(&[SIGINT]);
    assert_eq!(in_child(|| exit(kill(1, SIGINT) as i32 + 3)), 3);
    sleep_blocking(1);
    ran(&[SIGINT]);
    assert_eq!(
        in_child(|| {
            assert_eq!(hold(bit(SIGINT)), 0);
            assert_eq!(kill(me(), SIGINT), 0);
            assert_eq!(handles(SIGINT, 0), notes as usize);
            ran(&[]);
            hold(0);
        }),
        -SIGINT
    );
    assert_eq!(
        in_child(|| {
            handles(SIGUSR1, undoes as usize);
            kill(me(), SIGUSR1);
        }),
        -SIGINT
    );
    // A handler that runs does not save the process from the signals without one.
    for signal in [SIGABRT, SIGKILL] {
        let child = fork();
        if child == 0 {
            handles(SIGUSR1, stays as usize);
            kill(me(), SIGUSR1);
            exit(1);
        }
        sleep_blocking(10);
        assert_eq!(kill(child as usize, SIGINT), 0);
        assert_eq!(kill(child as usize, signal), 0);
        assert_eq!(ended(child), -signal);
    }
    // No program is where the handler should be: nothing is mapped there, or data. A fault ends the process also if it handles SEGV.
    for handler in [NOWHERE, CELLS.as_ptr() as usize] {
        assert_eq!(
            in_child(|| {
                handles(SIGSEGV, notes as usize);
                handles(SIGUSR1, handler);
                kill(me(), SIGUSR1);
            }),
            -SIGSEGV
        );
    }
    assert_eq!(handles(SIGINT, 0), notes as usize);
    assert_eq!(kill(1, SIGINT), -1);
}

fn refusals() {
    let handler = notes as usize;
    handles(SIGUSR1, handler);
    let new = [sends_more as usize; 2];
    let old = [7usize; 2];
    let (from, to) = (new.as_ptr() as usize, old.as_ptr() as usize);
    for signal in [0, SIGKILL as usize, 18, 19, 32, 32 + SIGUSR1 as usize, 50, usize::MAX] {
        assert_eq!(call(SIGACTION, signal, from, to), -1);
    }
    // Nothing is mapped, or it is the program, which nobody may write to.
    let program = main as usize;
    for (from, to) in [(NOWHERE, to), (from, NOWHERE), (from, program), (usize::MAX - 3, to), (from, usize::MAX - 3)] {
        assert_eq!(call(SIGACTION, SIGUSR1 as usize, from, to), -1);
    }
    assert_eq!(core::hint::black_box(old), [7; 2]);
    // The program begins at address 0, so that is no reason to refuse to read there.
    assert_eq!(call(SIGACTION, SIGUSR1 as usize, from, 0), -1);
    assert_eq!(call(SIGACTION, SIGUSR1 as usize, 0, to), 0);
    assert_eq!(core::hint::black_box(old), [handler, 7]);
    let first: usize;
    // SAFETY: the program begins at address 0, and may read itself.
    unsafe { core::arch::asm!("ld {}, 0(zero)", out(reg) first) };
    assert_eq!(handles(SIGUSR1, handler), first);
    // The kernel reads before it writes, also if both are the same place, which here lies on two pages. It takes the low half of the register as the signal.
    assert_eq!(call(MMAP, NOWHERE, 2 << 12, 3), 0);
    let word = (NOWHERE + 4091) as *mut usize;
    // SAFETY: the two pages are mapped, and nothing else uses them.
    unsafe { word.write_unaligned(sends_more as usize) };
    assert_eq!(call(SIGACTION, 1 << 32 | SIGUSR1 as usize, word as usize, word as usize), 0);
    assert_eq!(unsafe { word.read_unaligned() }, handler);
    assert_eq!(call(MUNMAP, NOWHERE, 2 << 12, 0), 0);
    assert_eq!(handles(SIGUSR1, 0), sends_more as usize);
    // No handler runs.
    assert_eq!(call(SIGRETURN, 0, 0, 0), -1);
}

static INSIDE: AtomicBool = AtomicBool::new(false);
static TRIED: AtomicBool = AtomicBool::new(false);

extern "C" fn lets_try(signal: usize) -> ! {
    note(signal);
    INSIDE.store(true, SeqCst);
    while !TRIED.load(SeqCst) {}
    goes_back()
}

fn tries(_: usize) -> ! {
    while !INSIDE.load(SeqCst) {
        sleep_blocking(1);
    }
    assert_eq!(call(SIGRETURN, 0, 0, 0), -1);
    TRIED.store(true, SeqCst);
    exit(0)
}

/// Only the main thread returns from a handler.
fn by_thread() {
    INSIDE.store(false, SeqCst);
    TRIED.store(false, SeqCst);
    handles(SIGUSR1, lets_try as usize);
    let other = thread_create(tries as usize, 0);
    assert_eq!(kill(me(), SIGUSR1), 0);
    ran(&[SIGUSR1]);
    assert_eq!(waittid(other as usize), 0);
    handles(SIGUSR1, 0);
}

static CHILD: AtomicUsize = AtomicUsize::new(0);

extern "C" fn forks(signal: usize) -> ! {
    note(signal);
    CHILD.store(fork() as usize, SeqCst);
    CELLS[0].store(signal, SeqCst);
    goes_back()
}

extern "C" fn ends(_: usize) -> ! {
    exit(5)
}

/// A child that a handler makes goes on in the handler too, and each of the two returns from it to the same registers. The child has the handlers of its
/// parent. One of spawn has none and runs none, also if the process that had its entry before ended in one.
fn children() {
    handles(SIGUSR1, forks as usize);
    handles(SIGUSR2, notes as usize);
    keeps_registers(me(), 0);
    ran(&[SIGUSR1]);
    let child = CHILD.load(SeqCst) as isize;
    if child == 0 {
        assert_eq!(call(SIGRETURN, 0, 0, 0), -1);
        assert_eq!(kill(me(), SIGUSR2), 0);
        ran(&[SIGUSR2]);
        exit(17);
    }
    assert_eq!(ended(child), 17);
    ran(&[]);
    assert_eq!(
        in_child(|| {
            handles(SIGUSR1, ends as usize);
            kill(me(), SIGUSR1);
        }),
        5
    );
    let child = spawn(ME);
    assert_eq!(ended(child), 24);
    handles(SIGUSR1, 0);
    handles(SIGUSR2, 0);
}

fn after_spawn() -> ! {
    assert_eq!(handles(SIGUSR1, notes as usize) + handles(SIGUSR2, 0), 0);
    assert_eq!(kill(me(), SIGUSR1), 0);
    ran(&[SIGUSR1]);
    exit(24)
}

extern "C" fn execs(signal: usize) -> ! {
    note(signal);
    assert_eq!(kill(me(), SIGINT), 0);
    // An exec that fails changes nothing: INT is still handled, and this handler can return. The second file is there, and is no program.
    for name in ["no such file\0", "filea\0"] {
        assert_eq!(exec(name, &[core::ptr::null::<u8>()]), -1);
    }
    if CHILD.load(SeqCst) == 0 {
        goes_back();
    }
    assert_eq!(kill(me(), SIGUSR2), 0);
    exec(ME, &[ME.as_ptr(), ME.as_ptr(), core::ptr::null::<u8>()]);
    panic!("exec failed");
}

/// A handler has another program started. That has no handlers and is in none. INT, which would end it now, is gone; ABRT pends, as it is held back, and so
/// does USR2, which ends nobody.
fn new_program() {
    handles(SIGUSR1, execs as usize);
    for signal in [SIGINT, SIGABRT, SIGUSR2] {
        handles(signal, notes as usize);
    }
    CHILD.store(0, SeqCst);
    assert_eq!(kill(me(), SIGUSR1), 0);
    ran(&[SIGUSR1, SIGINT]);
    CHILD.store(1, SeqCst);
    assert_eq!(
        in_child(|| {
            hold(bit(SIGABRT));
            assert_eq!(kill(me(), SIGABRT), 0);
            kill(me(), SIGUSR1);
        }),
        -SIGABRT
    );
    for signal in [SIGUSR1, SIGINT, SIGABRT, SIGUSR2] {
        handles(signal, 0);
    }
}

fn after_exec() -> ! {
    assert_eq!(call(SIGRETURN, 0, 0, 0), -1);
    assert_eq!(hold(bit(SIGABRT)), bit(SIGABRT) as isize);
    assert_eq!(handles(SIGUSR1, notes as usize), 0);
    ran(&[]);
    assert_eq!(handles(SIGUSR2, notes as usize), 0);
    ran(&[SIGUSR2]);
    assert_eq!(handles(SIGINT, 0), 0);
    hold(0);
    panic!("ABRT did not end it");
}

/// The most pages that a child can map at once, which tells how many frames are free.
fn room() -> i32 {
    in_child(|| {
        let (mut most, mut too_many) = (0, 1 << 15);
        while most + 1 < too_many {
            let pages = (most + too_many) / 2;
            if call(MMAP, NOWHERE, pages << 12, 3) == 0 {
                assert_eq!(call(MUNMAP, NOWHERE, pages << 12, 0), 0);
                most = pages;
            } else {
                too_many = pages;
            }
        }
        exit(most as i32)
    })
}

#[no_mangle]
fn main(argc: usize, _argv: &[&str]) -> i32 {
    if argc == 2 {
        after_exec();
    }
    if getpid() != 1 {
        after_spawn();
    }
    let before = room();
    assert!(before > 1000);
    handles(SIGUSR1, notes as usize);
    for _ in 0..1000 {
        assert_eq!(kill(1, SIGUSR1), 0);
    }
    assert_eq!(RUNS.swap(0, SeqCst), 1000);
    handles(SIGUSR1, 0);
    for _ in 0..3 {
        registers();
        waits();
        order();
        lethal();
        refusals();
        by_thread();
        children();
        new_program();
    }
    assert_eq!(room(), before);
    println!("the handlers are as they should be");
    0
}
