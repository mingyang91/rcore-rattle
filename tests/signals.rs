//! What sigprocmask holds back, what kill leaves pending, and what ends a process when it lets go. `scripts/run-qemu.sh` starts this as the initial
//! process. It says that all was as it should be, and ends by a signal that it held back; a check that fails panics. A child starts this program again
//! to see what exec and spawn leave.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{
    close, exec, exit, fork, getpid, kill, mutex_blocking_create, mutex_lock, mutex_unlock, open, pipe, read, sleep_blocking, spawn, thread_create, unlink,
    wait, waittid, write, OpenFlags, SIGABRT, SIGILL, SIGINT, SIGKILL, SIGSEGV,
};

const ME: &str = "signals\0";
const SIGPROCMASK: usize = 135;
const MUNMAP: usize = 215;
const MMAP: usize = 222;
const WAITPID: usize = 260;
/// A signal that ends nobody.
const USR1: i32 = 10;
const ALL: usize = 0xffff_ffff;

/// One system call. The library's sigprocmask takes and gives an i32 on some versions, and its waitpid waits.
fn call(id: usize, a0: usize, a1: usize, a2: usize) -> isize {
    let answer: isize;
    // SAFETY: of the calls made here only waitpid changes memory in use, the exit code that a1 points to.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a2") a2, in("a7") id) };
    answer
}

/// Holds back the signals of `mask` from now on, and returns those held back before.
fn hold(mask: usize) -> isize {
    call(SIGPROCMASK, mask, 0, 0)
}

fn bit(signal: i32) -> usize {
    1 << signal
}

fn me() -> usize {
    getpid() as usize
}

fn ends() -> (usize, usize) {
    let mut fds = [0; 2];
    assert_eq!(pipe(&mut fds), 0);
    (fds[0], fds[1])
}

/// Runs `body` in a child, and returns what the child exits with.
fn in_child(body: impl FnOnce()) -> i32 {
    let pid = fork();
    if pid == 0 {
        body();
        exit(0);
    }
    let mut code = 1;
    assert_eq!(wait(&mut code), pid);
    code
}

/// A child that does `body`, which begins by holding signals back. The parent goes on when that says so.
fn starts(body: impl FnOnce(usize)) -> usize {
    let (from, to) = ends();
    let child = fork();
    if child == 0 {
        assert_eq!(close(from), 0);
        body(to);
        exit(0);
    }
    assert_eq!(close(to), 0);
    assert_eq!(read(from, &mut [0]), 1);
    assert_eq!(close(from), 0);
    child as usize
}

fn begun(to: usize) {
    assert_eq!(write(to, &[1]), 1);
    assert_eq!(close(to), 0);
}

fn runs(child: usize) {
    let mut code = 1;
    assert_eq!(call(WAITPID, child, &mut code as *mut i32 as usize, 0), -2);
}

fn ended(child: usize, with: i32) {
    let mut code = 1;
    assert_eq!(wait(&mut code), child as isize);
    assert_eq!(code, with);
}

fn holds() {
    // The answer is what was held back before, as a number without a sign. The kernel reads the low half of the register.
    assert_eq!(hold(ALL), 0);
    assert_eq!(hold(1 << 32 | 4), ALL as isize);
    assert_eq!(hold(0), 4);
    // The least of the signals that pend and are let go ends the process, in the call that lets go.
    let last = |mask: usize| {
        move || {
            hold(ALL);
            for signal in [SIGSEGV, SIGABRT, USR1, SIGINT] {
                assert_eq!(kill(me(), signal), 0);
            }
            hold(mask);
            panic!("the signals did not end it");
        }
    };
    assert_eq!(in_child(last(0)), -SIGINT);
    assert_eq!(in_child(last(bit(SIGINT))), -SIGABRT);
    assert_eq!(in_child(last(bit(SIGINT) | bit(SIGABRT))), -SIGSEGV);
    assert_eq!(
        in_child(|| {
            hold(ALL);
            for signal in [SIGSEGV, SIGABRT, USR1, SIGINT] {
                assert_eq!(kill(me(), signal), 0);
            }
            // The one that it lets go of ends nobody.
            assert_eq!(hold(ALL & !bit(USR1)), ALL as isize);
            exit(17)
        }),
        17
    );
    // Nobody can hold back KILL.
    assert_eq!(
        in_child(|| {
            hold(ALL);
            kill(me(), SIGKILL);
            panic!("KILL was held back");
        }),
        -SIGKILL
    );
    // What is not held back ends it at once, while others are.
    assert_eq!(
        in_child(|| {
            hold(ALL & !bit(SIGILL));
            kill(me(), SIGILL);
            panic!("ILL was held back");
        }),
        -SIGILL
    );
}

/// Another process sends a signal that is held back, while the one that it goes to computes, sleeps, or waits for a pipe. That goes on until it lets go.
fn from_another() {
    for way in 0..3 {
        let (go, tell) = ends();
        let (answer, say) = ends();
        let child = starts(|to| {
            assert_eq!(close(tell), 0);
            assert_eq!(hold(bit(SIGINT)), 0);
            begun(to);
            match way {
                0 => {
                    for i in 0..30_000_000 {
                        core::hint::black_box(i);
                    }
                }
                1 => {
                    sleep_blocking(150);
                }
                _ => {}
            }
            assert_eq!(read(go, &mut [0]), 1);
            assert_eq!(write(say, &[7]), 1);
            assert_eq!(read(go, &mut [0]), 1);
            hold(0);
            assert_eq!(write(say, &[8]), 1);
        });
        assert_eq!(close(go), 0);
        assert_eq!(close(say), 0);
        sleep_blocking(20);
        // The second signal finds the first one pending, and nothing changes.
        assert_eq!(kill(child, SIGINT), 0);
        assert_eq!(kill(child, SIGINT), 0);
        sleep_blocking(20);
        runs(child);
        assert_eq!(write(tell, &[1]), 1);
        let mut byte = [0];
        assert_eq!(read(answer, &mut byte), 1);
        assert_eq!(byte[0], 7);
        runs(child);
        assert_eq!(write(tell, &[1]), 1);
        // It ends with the signal: nobody can write to the pipe any more, and nothing was written.
        assert_eq!(read(answer, &mut byte), 0);
        ended(child, -SIGINT);
        assert_eq!(close(tell), 0);
        assert_eq!(close(answer), 0);
    }
    // KILL ends it whatever it holds back, and so does another signal than the one held back.
    for signal in [SIGKILL, SIGABRT] {
        let child = starts(|to| {
            hold(bit(SIGKILL) | bit(SIGINT));
            begun(to);
            loop {}
        });
        assert_eq!(kill(child, SIGINT), 0);
        runs(child);
        assert_eq!(kill(child, signal), 0);
        ended(child, -signal);
    }
}

fn refusals() {
    let child = starts(|to| {
        begun(to);
        loop {}
    });
    // These pend, and end nobody.
    for signal in [1, 3, 5, 7, USR1, USR1, 12, 15, 17, 20, 31] {
        assert_eq!(kill(child, signal), 0);
    }
    for signal in [0, 18, 19, 32, 32 + 9, 1 << 19, -9, i32::MIN] {
        assert_eq!(kill(child, signal), -1);
    }
    runs(child);
    assert_eq!(kill(child, SIGINT), 0);
    ended(child, -SIGINT);
    assert_eq!(kill(child, USR1), -1);
    // A signal that is refused leaves nothing behind that could end the process when it lets go of all.
    assert_eq!(
        in_child(|| {
            hold(ALL);
            for signal in [0, 18, 19, 32, 32 + SIGINT] {
                assert_eq!(kill(me(), signal), -1);
            }
            hold(0);
            exit(17)
        }),
        17
    );
}

/// A child holds back what its parent does if fork makes it, and nothing if spawn does. Nothing pends for it, also if its entry is that of a process for
/// which much did.
fn inherited() {
    assert_eq!(
        in_child(|| {
            assert_eq!(hold(bit(SIGINT) | bit(USR1)), 0);
            assert_eq!(kill(me(), SIGINT), 0);
            let code = in_child(|| {
                assert_eq!(hold(0), (bit(SIGINT) | bit(USR1)) as isize);
                exit(5)
            });
            assert_eq!(code, 5);
            hold(0);
        }),
        -SIGINT
    );
    let leaves = |mask: usize| {
        let old = starts(|to| {
            hold(mask);
            begun(to);
            loop {}
        });
        for signal in [SIGINT, SIGABRT, SIGSEGV] {
            assert_eq!(kill(old, signal), 0);
        }
        assert_eq!(kill(old, SIGKILL), 0);
        ended(old, -SIGKILL);
    };
    leaves(ALL);
    assert_eq!(in_child(|| assert_eq!(hold(0), 0)), 0);
    leaves(ALL);
    ended(spawn(ME) as usize, 24);
}

/// What the program does when exec has started it, in a child that held INT back and sent it to itself: both are as they were.
fn after_exec() -> ! {
    if hold(bit(SIGINT)) != bit(SIGINT) as isize {
        exit(21);
    }
    hold(0);
    exit(22)
}

/// What it does when spawn has started it: nothing is held back, and nothing pends.
fn after_spawn() -> ! {
    if hold(0) != 0 {
        exit(23);
    }
    exit(24)
}

fn new_programs() {
    assert_eq!(
        in_child(|| {
            hold(bit(SIGINT));
            assert_eq!(kill(me(), SIGINT), 0);
            // An exec that fails changes nothing either.
            assert_eq!(exec("no such file\0", &[core::ptr::null::<u8>()]), -1);
            assert_eq!(hold(bit(SIGINT)), bit(SIGINT) as isize);
            exec(ME, &[ME.as_ptr(), ME.as_ptr(), core::ptr::null::<u8>()]);
        }),
        -SIGINT
    );
    assert_eq!(
        in_child(|| {
            hold(bit(SIGINT));
            assert_eq!(kill(me(), SIGINT), 0);
            let child = spawn(ME);
            assert!(child > 0);
            ended(child as usize, 24);
        }),
        0
    );
}

fn lets_go(_: usize) -> ! {
    hold(0);
    println!("the thread did not end its process");
    exit(1)
}

/// The signals are those of the process: any of its threads may let go, and all end. A file that is open without a name goes then
/// (`scripts/run-qemu.sh` looks at the disk).
fn by_thread() {
    assert_eq!(
        in_child(|| {
            hold(bit(SIGINT));
            assert_eq!(kill(me(), SIGINT), 0);
            let fd = open("unnamed\0", OpenFlags::CREATE | OpenFlags::WRONLY);
            assert!(fd > 0);
            assert_eq!(write(fd as usize, &[1; 5000]), 5000);
            assert_eq!(unlink("unnamed\0"), 0);
            assert!(thread_create(lets_go as usize, 0) > 0);
            loop {}
        }),
        -SIGINT
    );
}

static COUNT: AtomicUsize = AtomicUsize::new(0);

fn counts(_: usize) -> ! {
    loop {
        COUNT.fetch_add(1, SeqCst);
    }
}

/// Whoever sends a signal that only pends runs on: another thread seldom gets a turn during the call.
fn keeps_its_turn() {
    assert_eq!(
        in_child(|| {
            assert!(thread_create(counts as usize, 0) > 0);
            while COUNT.load(SeqCst) == 0 {
                sleep_blocking(1);
            }
            let mut turns = 0;
            for _ in 0..1000 {
                let before = COUNT.load(SeqCst);
                assert_eq!(kill(me(), USR1), 0);
                turns += (COUNT.load(SeqCst) != before) as i32;
            }
            assert!(turns < 500, "{} turns", turns);
            exit(0)
        }),
        0
    );
}

fn sends_and_unlocks(mutex: usize) -> ! {
    mutex_lock(mutex);
    COUNT.store(1, SeqCst);
    sleep_blocking(20);
    // The main thread waits for the lock now.
    assert_eq!(kill(me(), USR1), 0);
    sleep_blocking(20);
    COUNT.store(2, SeqCst);
    mutex_unlock(mutex);
    exit(0)
}

/// A signal that only pends wakes nobody: a thread that waits for a lock has it when it goes on.
fn wakes_nobody() {
    let mutex = mutex_blocking_create() as usize;
    COUNT.store(0, SeqCst);
    let other = thread_create(sends_and_unlocks as usize, mutex);
    while COUNT.load(SeqCst) == 0 {
        sleep_blocking(1);
    }
    mutex_lock(mutex);
    assert_eq!(COUNT.load(SeqCst), 2);
    mutex_unlock(mutex);
    assert_eq!(waittid(other as usize), 0);
}

/// The initial process holds signals back as others do. Without that a signal which would end it is refused.
fn to_the_initial() {
    assert_eq!(me(), 1);
    assert_eq!(kill(1, SIGINT), -1);
    assert_eq!(in_child(|| exit(kill(1, SIGINT) as i32)), -1);
    assert_eq!(kill(1, USR1), 0);
    assert_eq!(hold(ALL), 0);
    assert_eq!(kill(1, SIGKILL), -1);
    assert_eq!(in_child(|| exit(kill(1, SIGINT) as i32 + 3)), 3);
    assert_eq!(hold(bit(SIGINT)), ALL as isize);
}

/// The most pages that a child can map at once, which tells how many frames are free.
fn room() -> i32 {
    in_child(|| {
        let (mut most, mut too_many) = (0, 1 << 15);
        while most + 1 < too_many {
            let pages = (most + too_many) / 2;
            if call(MMAP, 0x1000_0000, pages << 12, 3) == 0 {
                assert_eq!(call(MUNMAP, 0x1000_0000, pages << 12, 0), 0);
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
    for _ in 0..3 {
        holds();
        from_another();
        refusals();
        inherited();
        new_programs();
        by_thread();
        keeps_its_turn();
    }
    assert_eq!(room(), before);
    wakes_nobody();
    to_the_initial();
    println!("the signals are as they should be");
    hold(0);
    println!("the initial process went on");
    0
}
