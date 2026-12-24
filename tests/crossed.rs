//! Two processes wait for each other for ever: each reads an empty pipe that only the other can write to. As long as a third sleeps, there
//! is hope, and then the kernel reports that none is left and stops the machine. `scripts/run-qemu.sh` starts this as the initial process.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{close, exit, fork, pipe, read, sleep_blocking};

#[no_mangle]
pub fn main() -> i32 {
    let (mut mine, mut other) = ([0; 2], [0; 2]);
    assert_eq!(pipe(&mut mine), 0);
    assert_eq!(pipe(&mut other), 0);
    if fork() == 0 {
        for fd in [mine[0], mine[1], other[0], other[1]] {
            assert_eq!(close(fd), 0);
        }
        sleep_blocking(100);
        println!("the third process woke");
        exit(0);
    }
    if fork() == 0 {
        core::mem::swap(&mut mine, &mut other);
    }
    // Each keeps the end that it reads and the end that the other one waits for.
    assert_eq!(close(mine[1]), 0);
    assert_eq!(close(other[0]), 0);
    read(mine[0], &mut [0]);
    panic!("nobody wrote");
}
