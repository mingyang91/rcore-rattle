//! Calls that change the disk, for `scripts/crash.py`, which cuts the power at every write that they make. Before each call the program says what it is, and
//! waits for a byte, so that the script knows which writes are the call's: `open FD NAME` makes a file or empties it, `write FD AT LENGTH SEED` writes bytes of
//! `byte`, `link OLD NEW`, `unlink NAME`, `close FD`, `exit FD...` ends a process that alone has these files open, and
//! `end FD` the initial one. A check that fails panics.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{console::getchar, exit, fork, wait, OpenFlags};

static mut BUFFER: [u8; 40_000] = [0; 40_000];

/// Byte `i` of what the seed `seed` makes. No block is like another.
fn byte(seed: usize, i: usize) -> u8 {
    (i / 512 * 7 + i * 3 + seed) as u8
}

macro_rules! next {
    ($($what:tt)*) => {
        println!("next: {}", format_args!($($what)*));
        getchar();
    };
}

fn open(fd: isize, name: &str) {
    next!("open {} {}", fd, name.trim_end_matches('\0'));
    assert_eq!(user_lib::open(name, OpenFlags::CREATE | OpenFlags::WRONLY), fd);
}

fn write(fd: usize, at: usize, length: usize, seed: usize) {
    // SAFETY: each process has one thread, and no other borrow of BUFFER lives.
    let bytes = unsafe { &mut (*core::ptr::addr_of_mut!(BUFFER))[..length] };
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = byte(seed, i);
    }
    next!("write {} {} {} {}", fd, at, length, seed);
    assert_eq!(user_lib::write(fd, bytes), length as isize);
}

fn link(old: &str, new: &str) {
    next!("link {} {}", old.trim_end_matches('\0'), new.trim_end_matches('\0'));
    assert_eq!(user_lib::link(old, new), 0);
}

fn unlink(name: &str) {
    next!("unlink {}", name.trim_end_matches('\0'));
    assert_eq!(user_lib::unlink(name), 0);
}

fn close(fd: usize) {
    next!("close {}", fd);
    assert_eq!(user_lib::close(fd), 0);
}

#[no_mangle]
fn main() -> i32 {
    // A write of five pieces to a new file, which then gets a second name and is emptied.
    open(3, "a\0");
    write(3, 0, 36_000, 1);
    link("a\0", "b\0");
    open(4, "a\0");
    write(4, 0, 12_000, 2);
    // From here on the file is shorter than the place where the first descriptor is, so zeros go in first; then some of them are written over.
    write(3, 36_000, 10_000, 3);
    write(4, 12_000, 9_000, 4);
    // Its names go, and then the descriptors, so that the last close frees it.
    unlink("a\0");
    unlink("b\0");
    close(3);
    close(4);
    // A file that goes with its name.
    open(3, "c\0");
    write(3, 0, 700, 5);
    close(3);
    unlink("c\0");
    // A process that ends with four files open, three of them without a name.
    if fork() == 0 {
        for (fd, name, length) in [(3, "d\0", 5_000), (4, "e\0", 9_000), (5, "f\0", 15_000), (6, "g\0", 600)] {
            open(fd, name);
            write(fd as usize, 0, length, fd as usize);
        }
        unlink("d\0");
        unlink("e\0");
        unlink("f\0");
        next!("exit 3 4 5 6");
        exit(0);
    }
    let mut code = -1;
    wait(&mut code);
    assert_eq!(code, 0);
    // So does the initial process, with which the machine stops.
    open(3, "h\0");
    write(3, 0, 3_000, 6);
    unlink("h\0");
    next!("end 3");
    0
}
