//! What dup and close do to a process's descriptors, and what fork, spawn and exit do with them. `scripts/shell.py` starts it. It
//! says on the console, through a descriptor that dup made, that all was as it should be, and exits with 0. A check that fails
//! ends it with another code, since a panic says nothing while descriptor 1 is closed.
#![no_std]
#![no_main]

extern crate user_lib;

use user_lib::{close, dup, exit, fork, read, spawn, waitpid, write};

const NONE: &[u8] = b"this line must not appear\n";

fn check(line: u32, holds: bool) {
    if !holds {
        exit(line as i32);
    }
}

macro_rules! check {
    ($holds:expr) => {
        check(line!(), $holds)
    };
}

/// Waits for the child `pid`, which must exit with 0.
fn ends_well(pid: isize) -> bool {
    let mut code = -1;
    waitpid(pid as usize, &mut code) == pid && code == 0
}

#[no_mangle]
pub fn main() -> i32 {
    // Standard input and output, each for one direction only.
    check!(write(0, NONE) == -1);
    check!(read(1, &mut [0]) == -1);

    // What names nothing. A register is not cut to 32 bits.
    check!(close(3) == -1);
    check!(close(16) == -1);
    check!(close(usize::MAX) == -1);
    check!(dup(3) == -1);
    check!(dup((1 << 32) + 1) == -1);

    // The least number that is free, which is 1 once that is closed.
    check!(dup(1) == 3);
    check!(close(1) == 0);
    check!(close(1) == -1);
    check!(write(1, NONE) == -1);
    check!(write(3, b"descriptor 3 still prints\n") == 26);

    // A child starts with its parent's descriptors, and what it closes stays open in its parent.
    let child = fork();
    if child == 0 {
        check!(write(1, NONE) == -1);
        check!(write(3, b"the child has descriptor 3\n") == 27);
        check!(close(3) == 0);
        check!(close(2) == 0);
        check!(write(3, NONE) == -1);
        exit(0);
    }
    check!(ends_well(child));
    check!(write(3, b"the parent kept it\n") == 19);

    // A child that spawn makes has the standard ones, whatever its parent closed.
    check!(ends_well(spawn("ch2b_hello_world\0")));

    // Every number, and then none is left.
    check!(dup(3) == 1);
    for fd in 4..16 {
        check!(dup(3) == fd);
    }
    check!(dup(3) == -1);
    // Many children that end with all of them open. A fork that did not count one would let the entry of standard output go
    // too soon.
    for _ in 0..100 {
        let child = fork();
        if child == 0 {
            exit(0);
        }
        check!(ends_well(child));
    }
    for fd in 0..15 {
        check!(close(fd) == 0);
    }
    // The next child takes the place of those, and has only what its parent has: nothing is left over from them.
    let child = fork();
    if child == 0 {
        for fd in 0..15 {
            check!(close(fd) == -1);
        }
        exit(0);
    }
    check!(ends_well(child));
    check!(write(15, b"the descriptors are as they should be\n") == 38);
    0
}
