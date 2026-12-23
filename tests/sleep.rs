//! Sleep, system call 101, which no reference test makes with one thread. Three children and their parent sleep for
//! different times, all at once at first, so that the kernel has nothing to run. scripts/run-qemu.sh starts this as the
//! initial process, and checks the order in which the children wake.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{fork, get_time, wait};

/// The library's `sleep_blocking` drops the answer.
fn sleep(ms: usize) -> isize {
    let answer: isize;
    // SAFETY: the call changes no memory and no register but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") ms => answer, in("a7") 101) };
    answer
}

/// Sleeps, and checks that it was long enough but not much longer.
fn nap(ms: isize) {
    let start = get_time();
    assert_eq!(sleep(ms as usize), 0);
    let took = get_time() - start;
    // get_time rounds each reading down to a millisecond.
    assert!(took + 1 >= ms && took < ms + 500, "slept {} ms instead of {}", took, ms);
}

#[no_mangle]
fn main() -> i32 {
    assert_eq!(sleep(1 << 40), -1);
    for ms in [900, 300, 600] {
        if fork() == 0 {
            nap(ms);
            println!("woke after {}", ms);
            return 0;
        }
    }
    nap(450);
    // The child that is due at 600 wakes while this one runs.
    let until = get_time() + 300;
    while get_time() < until {}
    let mut code = 0;
    for _ in 0..3 {
        while wait(&mut code) < 0 {
            nap(20);
        }
        assert_eq!(code, 0);
    }
    println!("sleep test passed!");
    0
}
