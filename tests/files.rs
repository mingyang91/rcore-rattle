//! What openat, read and close do with files of the disk, what dup, fork and threads do with the place a file is read at, and what
//! the kernel refuses. The disk has `filea`: the numbers [0000] to [0199], 1200 bytes. `scripts/shell.py` starts it. It says that
//! all was as it should be and exits with 0; a check that fails ends it with the number of its line.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{close, dup, exec, exit, fork, open, read, spawn, thread_create, waitpid, waittid, write, OpenFlags};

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

/// The six bytes of number `n` in `filea`.
fn number(n: usize) -> [u8; 6] {
    let digit = |unit| b'0' + (n / unit % 10) as u8;
    [b'[', digit(1000), digit(100), digit(10), digit(1), b']']
}

/// Reads the next six bytes of `fd`, which must be number `n`.
fn next(fd: usize, n: usize) -> bool {
    let mut bytes = [0; 6];
    read(fd, &mut bytes) == 6 && bytes == number(n)
}

/// A thread that reads on in `fd`, makes another descriptor of it and closes the first.
fn swaps(fd: usize) -> ! {
    check!(next(fd, 1));
    check!(dup(fd) == 4);
    check!(close(fd) == 0);
    exit(0)
}

#[no_mangle]
pub fn main() -> i32 {
    // Only a file that is there opens, and only for reading.
    check!(open("no_such_file\0", OpenFlags::RDONLY) == -1);
    check!(open("filea\0", OpenFlags::WRONLY) == -1);
    check!(open("filea\0", OpenFlags::RDWR) == -1);
    check!(open("filea\0", OpenFlags::TRUNC) == -1);
    check!(open("new\0", OpenFlags::CREATE | OpenFlags::WRONLY) == -1);
    check!(open("new\0", OpenFlags::RDONLY) == -1);
    // A file that is no program is not run.
    check!(spawn("filea\0") == -1);
    check!(exec("filea\0", &[core::ptr::null()]) == -1);

    check!(open("filea\0", OpenFlags::RDONLY) == 3);
    check!(next(3, 0));
    // What dup made reads on from the same place, and so does a child.
    check!(dup(3) == 4);
    check!(next(4, 1));
    let child = fork();
    if child == 0 {
        check!(next(3, 2));
        check!(close(3) == 0);
        check!(next(4, 3));
        exit(0);
    }
    check!(ends_well(child));
    check!(next(3, 4));
    // Opened again, it is read from the start, and each has a place of its own.
    check!(open("filea\0", OpenFlags::RDONLY) == 5);
    check!(next(5, 0));
    check!(next(3, 5));
    // A buffer that is not the program's: nothing is read, and the place stays.
    // SAFETY: no Rust code reads or writes through the slice; the kernel, which gets its address, refuses it.
    let nowhere = unsafe { core::slice::from_raw_parts_mut(16 as *mut u8, 6) };
    check!(read(3, nowhere) == -1);
    check!(next(3, 6));
    // The rest at once, over the ends of the blocks, and then nothing.
    let mut rest = [0; 2000];
    check!(read(3, &mut rest) == 1200 - 7 * 6);
    for (i, bytes) in rest[..1200 - 7 * 6].chunks(6).enumerate() {
        check!(bytes == number(7 + i));
    }
    check!(read(3, &mut rest) == 0);

    check!(write(3, b"x") == -1);
    check!(close(3) == 0);
    check!(close(4) == 0);
    check!(close(5) == 0);
    check!(read(3, &mut rest) == -1);
    // An entry of the kernel's table that is used again is read from the start.
    check!(open("filea\0", OpenFlags::RDONLY) == 3);
    check!(next(3, 0));
    // The threads of a process have the same descriptors, so what one closes is closed for all, and what it opened stays when it
    // exits. While it is there, spawn loads a program, and exec, which would take its memory away, does not.
    let thread = thread_create(swaps as usize, 3);
    check!(thread > 0);
    check!(ends_well(spawn("ch2b_hello_world\0")));
    check!(exec("ch2b_hello_world\0", &[core::ptr::null()]) == -1);
    check!(waittid(thread as usize) == 0);
    check!(read(3, &mut rest) == -1);
    check!(next(4, 2));
    check!(close(4) == 0);
    println!("the files are as they should be");
    0
}
