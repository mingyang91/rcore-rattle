//! listen and accept, and read, write and close on a TCP connection: which segments it takes, what it answers, how much it keeps, how a write is cut into segments, what the
//! end of a connection does on either side, how many SYNs a listener keeps, and who has a connection after fork, close, exit and a signal. `scripts/net.py` starts this as the initial
//! process and is the other end of the cable. Before each step this prints the step's name and waits for a line, so that the script knows when segments may come; what the
//! script sends, and what must come back, is written there. This says that all was as it should be; a check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicIsize, AtomicUsize, Ordering::SeqCst};
use user_lib::{accept, close, connect, console::getchar, dup, exit, fork, kill, listen, read, sleep_blocking, thread_create, wait, waittid, write, SIGKILL};

const HOST: u32 = 0x0a00_0202;
const PORT: u16 = 80;
static mut BUFFER: [u8; 5000] = [0; 5000];

fn buffer() -> &'static mut [u8; 5000] {
    // SAFETY: only the main thread of a process uses it.
    unsafe { &mut *core::ptr::addr_of_mut!(BUFFER) }
}

fn step(name: &str) {
    println!("step {}", name);
    while getchar() != b'\n' {}
}

fn listens(port: u16) -> usize {
    let fd = listen(port);
    assert!(fd > 2);
    fd as usize
}

fn accepts(door: usize) -> usize {
    let fd = accept(door);
    assert!(fd > 2);
    fd as usize
}

fn gets(fd: usize, expected: &[u8]) {
    let mut bytes = [0; 64];
    let n = read(fd, &mut bytes);
    assert_eq!(n, expected.len() as isize);
    assert_eq!(&bytes[..n as usize], expected);
}

fn closes(fds: &[usize]) {
    for &fd in fds {
        assert_eq!(close(fd), 0);
    }
}

/// Byte i of what the script sends and this writes.
fn pattern(i: usize) -> u8 {
    (i * 7 % 251) as u8
}

/// What a listener takes, and what the calls do with one.
fn listening() -> usize {
    let door = listens(PORT);
    assert_eq!(door, 3);
    // There is one for a port, and a call that fails takes no descriptor. Datagrams are apart from connections.
    assert_eq!(listen(PORT), -1);
    let other = listens(PORT + 1);
    let datagrams = connect(HOST, PORT, 5000);
    assert_eq!((other, datagrams), (4, 5));
    // It has nothing to read, and nobody to write to; and nothing else can accept.
    assert_eq!(read(door, &mut [0]), -1);
    assert_eq!(write(door, b"x"), -1);
    for fd in [0, 1, 5, 6, 100] {
        assert_eq!(accept(fd), -1);
    }
    step("listening");
    let fd = accepts(door);
    assert_eq!(fd, 6);
    assert_eq!(accept(fd), -1);
    closes(&[other, datagrams as usize]);
    step("accepted");
    gets(fd, b"hello");
    closes(&[fd]);
    step("closed");
    door
}

/// The bytes of the stream come in their order, each once, whatever segments bring them, and a read takes what there is.
fn stream(door: usize) {
    let fd = accepts(door);
    step("stream");
    gets(fd, b"abcdefghi");
    step("pieces");
    let mut bytes = [0; 4];
    assert_eq!(read(fd, &mut []), 0);
    assert_eq!(read(fd, &mut bytes), 4);
    assert_eq!(&bytes, b"0123");
    gets(fd, b"456789");
    closes(&[fd]);
}

/// A connection keeps 4096 bytes, and says how many more it has room for.
fn window(door: usize) {
    let fd = accepts(door);
    step("full");
    assert_eq!(read(fd, &mut buffer()[..100]), 100);
    step("room again");
    assert_eq!(read(fd, &mut buffer()[100..]), 4096);
    for i in 0..4196 {
        assert_eq!(buffer()[i], pattern(i));
    }
    closes(&[fd]);
}

/// A write sends all of its bytes, in as many segments as it takes.
fn writes(door: usize) {
    let fd = accepts(door);
    for i in 0..5000 {
        buffer()[i] = pattern(i);
    }
    for len in [0, 1, 1460, 1461, 2920, 5000] {
        assert_eq!(write(fd, &buffer()[..len]), len as isize);
    }
    // SAFETY: no Rust code reads through the slice; the kernel, which gets its address, refuses it.
    assert_eq!(write(fd, unsafe { core::slice::from_raw_parts((1 << 30) as *const u8, 6) }), -1);
    step("written");
    closes(&[fd]);
}

/// Each connection has its own stream, and its own numbers.
fn two(door: usize) {
    let (one, other, far) = (accepts(door), accepts(door), accepts(door));
    step("three");
    gets(other, b"the other");
    gets(one, b"the one");
    gets(far, b"another host");
    assert_eq!(write(far, b"3"), 1);
    assert_eq!(write(one, b"1"), 1);
    assert_eq!(write(other, b"2"), 1);
    closes(&[other, one, far]);
}

const WAITS: isize = -100;
static ANSWER: AtomicIsize = AtomicIsize::new(WAITS);
static FD: AtomicUsize = AtomicUsize::new(0);

fn reads() -> ! {
    ANSWER.store(read(FD.load(SeqCst), &mut [0; 64]), SeqCst);
    exit(0)
}

fn takes() -> ! {
    ANSWER.store(accept(FD.load(SeqCst)), SeqCst);
    exit(0)
}

/// Another thread waits in `call` for `fd`. This one says so and computes, until the other has its answer.
fn waits(call: fn() -> !, fd: usize, name: &str) -> isize {
    ANSWER.store(WAITS, SeqCst);
    FD.store(fd, SeqCst);
    let thread = thread_create(call as usize, 0) as usize;
    sleep_blocking(30);
    assert_eq!(ANSWER.load(SeqCst), WAITS);
    println!("{}", name);
    while ANSWER.load(SeqCst) == WAITS {}
    assert_eq!(waittid(thread), 0);
    ANSWER.load(SeqCst)
}

/// While one thread waits, for a connection, for bytes, or for the end of the stream, another computes.
fn waiting(door: usize) {
    let fd = waits(takes, door, "waits for a connection") as usize;
    assert_eq!(waits(reads, fd, "waits for bytes"), 5);
    assert_eq!(waits(reads, fd, "waits for the end"), 0);
    // The other side sends no more, and says so again to who asks again; but it still reads.
    assert_eq!(read(fd, &mut [0]), 0);
    assert_eq!(write(fd, b"still here"), 10);
    step("half closed");
    assert_eq!(read(fd, &mut [0]), 0);
    closes(&[fd]);
    // Bytes that came before the end are read before it.
    let fd = accepts(door);
    step("bytes and the end");
    gets(fd, b"last");
    gets(fd, b"");
    closes(&[fd]);
    println!("all wait");
    let fd = accepts(door);
    gets(fd, b"at last");
    closes(&[fd]);
}

/// The other side breaks the connection.
fn broken(door: usize) {
    let fd = accepts(door);
    assert_eq!(waits(reads, fd, "waits for a reset"), -1);
    assert_eq!(read(fd, &mut [0]), -1);
    assert_eq!(write(fd, b"x"), -1);
    step("broken");
    // Nothing goes out for it.
    closes(&[fd]);
    step("closed again");
    let fd = accepts(door);
    step("bytes and a reset");
    // What came before is still there.
    gets(fd, b"rest");
    assert_eq!(read(fd, &mut [0; 8]), -1);
    closes(&[fd]);
}

/// Whoever closes the descriptor that another thread waits for wakes it.
fn left(door: usize) {
    let fd = accepts(door);
    for (call, fd) in [(reads as fn() -> !, fd), (takes, listens(PORT + 1))] {
        ANSWER.store(WAITS, SeqCst);
        FD.store(fd, SeqCst);
        let thread = thread_create(call as usize, 0) as usize;
        sleep_blocking(30);
        assert_eq!(ANSWER.load(SeqCst), WAITS);
        closes(&[fd]);
        assert_eq!(waittid(thread), 0);
        assert_eq!(ANSWER.load(SeqCst), -1);
    }
}

/// A listener keeps the first 4 SYNs, each once.
fn asks(door: usize) {
    step("five");
    let mut fds = [0; 5];
    for fd in &mut fds[..4] {
        *fd = accepts(door);
    }
    fds[4] = waits(takes, door, "waits for the fifth") as usize;
    step("five accepted");
    // The connections are those of the SYNs, in their order.
    for (i, &fd) in fds.iter().enumerate() {
        gets(fd, &[b'0' + i as u8]);
    }
    closes(&fds);
    // What waits at a listener that is closed is gone.
    let other = listens(PORT + 1);
    step("nobody accepts");
    closes(&[other]);
    let other = listens(PORT + 1);
    println!("listens again");
    assert_eq!(accepts(other), other + 1);
    closes(&[other, other + 1]);
}

/// If there is no room for a connection, accept fails, and the SYN waits on: first the process has no descriptor, and then every socket is somebody's.
fn no_room(door: usize) {
    step("no room");
    for i in 0..12 {
        assert_eq!(connect(HOST, 2000, i), 4 + i as isize);
    }
    assert_eq!(accept(door), -1);
    if fork() == 0 {
        // The parent still has all of the sockets, so 3 more are all that there are.
        closes(&[4, 5, 6, 7]);
        for i in 0..3 {
            assert_eq!(connect(HOST, 2001, i), 4 + i as isize);
        }
        assert_eq!(accept(door), -1);
        exit(0);
    }
    ended();
    closes(&[7]);
    let fd = accepts(door);
    assert_eq!(fd, 7);
    for fd in 4..16 {
        closes(&[fd]);
    }
}

fn ended() {
    let mut code = -1;
    assert!(wait(&mut code) > 0);
    assert_eq!(code, 0);
}

/// After fork both processes have the connection. It ends when both have closed it, once.
fn shared(door: usize) {
    let fd = accepts(door);
    if fork() == 0 {
        assert_eq!(write(fd, b"from the child"), 14);
        exit(0);
    }
    ended();
    let copy = dup(fd) as usize;
    closes(&[fd]);
    step("one process");
    assert_eq!(write(copy, b"from the parent"), 15);
    closes(&[copy]);
    step("nobody");
    // A process that ends closes what it has.
    if fork() == 0 {
        accepts(door);
        accepts(door);
        exit(0);
    }
    ended();
}

/// Of two segments that differ in the checksum alone, a connection takes the one whose checksum is right. Then a signal ends the last process that has the connection, which
/// waits for bytes, and the connection ends once.
fn killed(door: usize) {
    let fd = accepts(door);
    step("checksum");
    gets(fd, b"checked");
    let child = fork();
    if child == 0 {
        read(fd, &mut [0]);
        panic!("nothing comes, and the connection does not end");
    }
    closes(&[fd]);
    step("the child has it");
    assert_eq!(kill(child as usize, SIGKILL), 0);
    let mut code = 0;
    assert_eq!(wait(&mut code), child);
    assert_eq!(code, -SIGKILL);
    step("killed");
}

#[no_mangle]
pub fn main() -> i32 {
    let door = listening();
    stream(door);
    window(door);
    writes(door);
    two(door);
    waiting(door);
    broken(door);
    left(door);
    asks(door);
    no_room(door);
    shared(door);
    killed(door);
    closes(&[door]);
    step("end");
    println!("the connections are as they should be");
    0
}
