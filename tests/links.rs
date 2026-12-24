//! What linkat, unlinkat and fstat do, and when a file that has no name goes: with the last descriptor of all processes, also of one that is killed,
//! and once. The threads of a process share its descriptors.
//! `scripts/run-qemu.sh` boots it twice on one disk. The first run ends while a child has a file open that has no name any more, so
//! that the kernel finds it when it checks the disk for the second. It exits with 0 if all is as it should be; a check that fails
//! ends it with the number of its line.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::convert::TryInto;
use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use user_lib::{
    close, dup, exec, exit, fork, kill, link, mmap, open, pipe, read, sleep_blocking, thread_create, unlink, waitpid, waittid, write,
    OpenFlags,
};

fn check(line: u32, holds: bool) {
    if !holds {
        println!("line {} does not hold", line);
        exit(line as i32);
    }
}

macro_rules! check {
    ($holds:expr) => {
        check(line!(), $holds)
    };
}

/// fstat, with 80 bytes anywhere.
fn stat_at(fd: usize, at: usize) -> isize {
    let answer: isize;
    // SAFETY: the kernel writes the 80 bytes at `at` or refuses; whoever calls this gives bytes of its own or none that are mapped.
    unsafe { core::arch::asm!("ecall", inlateout("a0") fd => answer, in("a1") at, in("a7") 80) };
    answer
}

/// The inode and the number of names, once all 80 bytes are right and those around them are untouched.
fn stat(fd: usize) -> (u64, u32) {
    let mut bytes = [0x5a_u8; 96];
    check!(stat_at(fd, core::ptr::addr_of_mut!(bytes) as usize + 8) == 0);
    let word = |i: usize| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    check!(word(0) == 0x5a5a_5a5a_5a5a_5a5a && word(88) == word(0));
    check!(word(8) == 0 && word(24) as u32 == 0o100000);
    check!(bytes[32..88].iter().all(|b| *b == 0));
    (word(16), (word(24) >> 32) as u32)
}

fn opened(path: &str, flags: OpenFlags) -> usize {
    let fd = open(path, flags);
    check!(fd >= 3);
    fd as usize
}

const NEW: OpenFlags = OpenFlags::from_bits_truncate(1 << 9 | 2);
const NOWHERE: *const u8 = 0x7000_0000 as *const u8;

/// The inode of a new file with this name. It is the lowest that is free.
fn made(path: &str) -> u64 {
    let fd = opened(path, NEW);
    let (inode, names) = stat(fd);
    check!(names == 1);
    check!(close(fd) == 0);
    inode
}

fn holds(fd: usize, text: &[u8]) -> bool {
    let mut bytes = [0u8; 64];
    read(fd, &mut bytes) == text.len() as isize && &bytes[..text.len()] == text
}

fn names() {
    let fd = opened("a\0", NEW);
    let (inode, names) = stat(fd);
    check!(names == 1);
    check!(link("a\0", "b\0") == 0);
    check!(stat(fd) == (inode, 2));
    // Names that no file can have or that one has, and a file that is not there.
    check!(link("a\0", "a\0") == -1);
    check!(link("a\0", "b\0") == -1);
    check!(link("a\0", "\0") == -1);
    check!(link("a\0", "a name of twenty-eight bytes\0") == -1);
    check!(link("none\0", "c\0") == -1);
    // SAFETY: no Rust code reads through it; the kernel, which gets its address, refuses it.
    let nowhere = unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(NOWHERE, 1)) };
    check!(link(nowhere, "c\0") == -1);
    check!(link("a\0", nowhere) == -1);
    check!(unlink(nowhere) == -1);
    check!(unlink("none\0") == -1);
    check!(unlink("\0") == -1);
    check!(stat(fd) == (inode, 2));
    check!(open("c\0", OpenFlags::RDONLY) == -1);
    // Both names lead to one file.
    check!(write(fd, b"one file") == 8);
    let other = opened("b\0", OpenFlags::RDONLY);
    check!(stat(other) == (inode, 2) && holds(other, b"one file"));
    check!(close(other) == 0);
    // The first name goes, and the file stays.
    check!(unlink("a\0") == 0);
    check!(unlink("a\0") == -1);
    check!(open("a\0", OpenFlags::RDONLY) == -1);
    check!(stat(fd) == (inode, 1));
    check!(close(fd) == 0);
    let fd = opened("b\0", OpenFlags::RDONLY);
    check!(stat(fd) == (inode, 1) && holds(fd, b"one file"));
    // The name can be used again, for another file.
    let again = opened("a\0", NEW);
    check!(stat(again).0 != inode && holds(again, b""));
    check!(close(again) == 0);
    check!(close(fd) == 0);
    check!(unlink("a\0") == 0);

    // More names than a block of the directory has entries, which are used again.
    for round in 0..3 {
        for i in 0..40u8 {
            let name = [b'n', b'0' + i / 10, b'0' + i % 10, 0];
            check!(link("b\0", core::str::from_utf8(&name).unwrap()) == 0);
        }
        let fd = opened("n39\0", OpenFlags::RDONLY);
        check!(stat(fd) == (inode, 41) && holds(fd, b"one file"));
        check!(close(fd) == 0);
        for i in 0..40u8 {
            let i = if round == 1 { 39 - i } else { i };
            let name = [b'n', b'0' + i / 10, b'0' + i % 10, 0];
            check!(unlink(core::str::from_utf8(&name).unwrap()) == 0);
        }
    }
    let fd = opened("b\0", OpenFlags::RDONLY);
    check!(stat(fd) == (inode, 1));
    check!(close(fd) == 0);
    check!(unlink("b\0") == 0);
    check!(made("a\0") == inode);
    check!(unlink("a\0") == 0);
}

fn refuses_stat() {
    for fd in [0, 1, 2, 3, 16, usize::MAX] {
        let mut bytes = [0x5a_u8; 80];
        check!(stat_at(fd, bytes.as_mut_ptr() as usize) == -1);
        check!(bytes.iter().all(|b| *b == 0x5a));
    }
    let fd = opened("a\0", NEW);
    check!(stat_at(fd, NOWHERE as usize) == -1);
    check!(stat_at(fd, usize::MAX - 8) == -1);
    // The last 40 bytes of a page: nothing is written, not even there.
    let page = 0x1000_0000;
    check!(mmap(page, 4096, 3) == 0);
    check!(stat_at(fd, page + 4096 - 40) == -1);
    // SAFETY: the page was mapped just now, and nothing else is in it.
    check!(unsafe { core::slice::from_raw_parts(page as *const u8, 4096) }.iter().all(|b| *b == 0));
    check!(stat_at(fd, page + 4096 - 80) == 0);
    check!(close(fd) == 0);
    check!(unlink("a\0") == 0);
}

fn ends_of_pipe() -> [usize; 2] {
    let mut fds = [0; 2];
    check!(pipe(&mut fds) == 0);
    fds
}

/// Tells the parent, and waits to be killed by it.
fn stays(to: usize) -> ! {
    check!(write(to, &[1]) == 1);
    sleep_blocking(1 << 30);
    exit(1)
}

fn kills(child: isize, from: usize) {
    check!(read(from, &mut [0]) == 1);
    check!(kill(child as usize, 9) == 0);
}

/// A file without a name stays until its last descriptor goes, whoever has it and however it was opened.
fn nameless() {
    let one = opened("a\0", NEW);
    let (inode, _) = stat(one);
    let two = opened("a\0", OpenFlags::RDWR);
    let three = dup(two) as usize;
    check!(write(one, b"still here") == 10);
    check!(unlink("a\0") == 0);
    check!(open("a\0", OpenFlags::RDONLY) == -1);
    check!(stat(one) == (inode, 0) && stat(two) == (inode, 0));
    // Its inode and its block are not given to another file.
    check!(made("b\0") != inode);
    check!(close(one) == 0);
    let other = opened("b\0", OpenFlags::WRONLY);
    check!(write(other, b"something else") == 14);
    check!(close(other) == 0);
    check!(close(three) == 0);
    check!(stat(two) == (inode, 0) && holds(two, b"still here"));
    check!(write(two, b", and longer") == 12);
    // A child has it too, and ends first. Then another one has the last descriptor.
    let child = fork();
    if child == 0 {
        exit(0);
    }
    check!(ends(child, 0));
    check!(stat(two) == (inode, 0));
    check!(made("c\0") != inode);
    check!(unlink("c\0") == 0);
    check!(close(two) == 0);
    // Now it is free, and taken once: the next two files are not one.
    check!(made("c\0") == inode);
    let next = made("d\0");
    check!(next != inode);
    for (how, code) in [(0, 7), (1, -11), (2, -9)] {
        check!(unlink("d\0") == 0);
        let [from, to] = ends_of_pipe();
        let child = fork();
        if child == 0 {
            let fd = opened("d\0", NEW);
            check!(stat(fd).0 == next);
            check!(opened("d\0", OpenFlags::RDONLY) != fd && dup(fd) > 0);
            check!(write(fd, &[1; 2000]) == 2000);
            check!(unlink("d\0") == 0);
            if how == 0 {
                exit(code);
            }
            if how == 2 {
                stays(to);
            }
            // SAFETY: it is not; the kernel ends the process.
            unsafe { core::ptr::read_volatile(NOWHERE) };
        }
        if how == 2 {
            kills(child, from);
        }
        check!(close(from) == 0 && close(to) == 0);
        check!(ends(child, code));
        check!(made("d\0") == next);
        check!(made("e\0") != next);
        check!(unlink("e\0") == 0);
    }
    // A kill that fails touches no file, whatever is at the address that its signal is.
    check!(kill(usize::MAX, "b\0".as_ptr() as i32) == -1);
    check!(close(opened("b\0", OpenFlags::RDONLY)) == 0);
    for name in ["b\0", "c\0", "d\0"] {
        check!(unlink(name) == 0);
    }
}

/// Six children have more than 64 open objects between them, and every descriptor. A file that is open behind all of these stays too.
fn crowd() {
    let count = opened("ready\0", OpenFlags::CREATE);
    let ready = stat(count).0;
    let note = opened("ready\0", OpenFlags::WRONLY);
    check!(close((1 << 32) + note) == -1);
    let mut children = [0; 6];
    for child in children.iter_mut() {
        *child = fork();
        if *child == 0 {
            while open("ready\0", OpenFlags::RDONLY) >= 0 {}
            check!(write(note, &[1]) == 1);
            check!(close(note) == 0);
            check!(close(note) == -1);
            while open("go\0", OpenFlags::RDONLY) < 0 {
                sleep_blocking(10);
            }
            exit(0);
        }
    }
    let mut there = 0;
    while there < children.len() as isize {
        sleep_blocking(10);
        let more = read(count, &mut [0; 8]);
        check!(more >= 0);
        there += more;
    }
    // Now all of them sleep at once.
    sleep_blocking(50);
    let fd = opened("a\0", NEW);
    let (inode, _) = stat(fd);
    check!(unlink("a\0") == 0);
    check!(stat(fd) == (inode, 0));
    check!(made("go\0") != inode);
    for child in children {
        check!(ends(child, 0));
    }
    // What the children had open is closed, and what the parent has is as it was.
    check!(write(count, b"x") == -1);
    for name in ["ready\0", "go\0"] {
        check!(unlink(name) == 0);
    }
    for fd in [count, note, fd] {
        check!(close(fd) == 0);
    }
    check!(made("a\0") == ready);
    check!(unlink("a\0") == 0);
}

/// How many numbers are in the file.
static WROTE: AtomicUsize = AtomicUsize::new(0);

/// Writes 0, 1, 2, ... until the descriptor is closed, and exits with how many went in.
fn counts(fd: usize) -> ! {
    let mut n = 0u64;
    while write(fd, &n.to_le_bytes()) == 8 {
        n += 1;
        WROTE.store(n as usize, SeqCst);
    }
    exit(n as i32)
}

/// Reads them until the descriptor is closed, and exits with how many there were.
fn follows(fd: usize) -> ! {
    let mut n = 0u64;
    let mut bytes = [0u8; 8];
    loop {
        match read(fd, &mut bytes) {
            0 => {}
            8 => {
                check!(u64::from_le_bytes(bytes) == n);
                n += 1;
            }
            _ => exit(n as i32),
        }
    }
}

fn unlinks(_: usize) -> ! {
    exit(unlink("a\0") as i32)
}

fn faults(_: usize) -> ! {
    // SAFETY: it is not; the kernel ends the process.
    unsafe { core::ptr::read_volatile(NOWHERE) };
    exit(0)
}

fn started(entry: fn(usize) -> !, arg: usize) -> usize {
    let thread = thread_create(entry as usize, arg);
    check!(thread > 0);
    thread as usize
}

/// Waits until 20 more numbers are in the file.
fn goes_on() {
    let before = WROTE.load(SeqCst);
    for _ in 0..500 {
        if WROTE.load(SeqCst) >= before + 20 {
            return;
        }
        sleep_blocking(10);
    }
    check!(false);
}

/// One thread writes a file and another reads it, while a third takes its name away and exits. It goes when the main thread closes the
/// last descriptor under them, or when the process ends, whichever thread ends it.
fn threads() {
    let fd = opened("a\0", NEW);
    let (inode, _) = stat(fd);
    let reader = opened("a\0", OpenFlags::RDONLY);
    let (writes, reads) = (started(counts, fd), started(follows, reader));
    goes_on();
    check!(waittid(started(unlinks, 0)) == 0);
    check!(open("a\0", OpenFlags::RDONLY) == -1);
    check!(stat(fd) == (inode, 0));
    goes_on();
    // While there are other threads, neither fork nor exec does anything.
    check!(fork() == -1);
    check!(exec("ch2b_hello_world\0", &[core::ptr::null()]) == -1);
    check!(made("b\0") != inode);
    goes_on();
    check!(close(fd) == 0);
    let wrote = waittid(writes);
    // The writer is gone, and the file is still there for the reader.
    check!(stat(reader) == (inode, 0));
    check!(close(reader) == 0);
    let there = waittid(reads);
    check!(wrote >= 60 && 0 < there && there <= wrote);
    check!(made("c\0") == inode);
    for name in ["b\0", "c\0"] {
        check!(unlink(name) == 0);
    }
    for (how, code) in [(0, 7), (1, -11), (2, -9)] {
        let [from, to] = ends_of_pipe();
        let child = fork();
        if child == 0 {
            let fd = opened("a\0", NEW);
            check!(stat(fd).0 == inode);
            started(counts, fd);
            started(follows, opened("a\0", OpenFlags::RDONLY));
            goes_on();
            check!(waittid(started(unlinks, 0)) == 0);
            goes_on();
            if how == 1 {
                started(faults, 0);
                sleep_blocking(5000);
            }
            if how == 2 {
                stays(to);
            }
            exit(code);
        }
        if how == 2 {
            kills(child, from);
        }
        check!(close(from) == 0 && close(to) == 0);
        check!(ends(child, code));
        check!(made("a\0") == inode);
        check!(unlink("a\0") == 0);
    }
}

fn ends(pid: isize, with: i32) -> bool {
    let mut code = 1;
    waitpid(pid as usize, &mut code) == pid && code == with
}

/// Large files that go again: with the last name, with the last descriptor, and with their process. A block that is lost makes the kernel
/// refuse the disk when it boots again, and an inode that is lost would have its blocks freed then, which `scripts/run-qemu.sh` would see.
fn large() {
    static PIECE: [u8; 30_000] = [7; 30_000];
    for i in 0..6 {
        let fd = opened("large\0", NEW);
        for _ in 0..6 {
            check!(write(fd, &PIECE) == PIECE.len() as isize);
        }
        if i % 3 == 0 {
            check!(close(fd) == 0);
            check!(unlink("large\0") == 0);
        } else {
            check!(unlink("large\0") == 0);
            if i % 3 == 1 {
                let child = fork();
                if child == 0 {
                    exit(0);
                }
                check!(ends(child, 0));
            }
            check!(close(fd) == 0);
        }
    }
}

#[no_mangle]
pub fn main() -> i32 {
    let mut inode = [0u8; 8];
    let kept = open("inode\0", OpenFlags::RDONLY);
    if kept >= 0 {
        check!(read(kept as usize, &mut inode) == 8);
        check!(close(kept as usize) == 0);
        // The file that the first run left open has no name, and the kernel freed it.
        check!(open("left\0", OpenFlags::RDONLY) == -1);
        check!(made("new\0") == u64::from_le_bytes(inode));
        check!(unlink("new\0") == 0);
        println!("the file without a name is gone");
        return 0;
    }
    names();
    refuses_stat();
    nameless();
    crowd();
    threads();
    large();
    let note = opened("inode\0", NEW);
    if fork() == 0 {
        let left = opened("left\0", NEW);
        check!(write(left, &[1; 5000]) == 5000);
        check!(unlink("left\0") == 0);
        check!(write(note, &stat(left).0.to_le_bytes()) == 8);
        loop {
            sleep_blocking(1000);
        }
    }
    let fd = opened("inode\0", OpenFlags::RDONLY);
    while read(fd, &mut inode) != 8 {
        sleep_blocking(10);
    }
    println!("the links are as they should be");
    0
}
