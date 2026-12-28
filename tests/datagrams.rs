//! connect, and read, write and close on a socket: which datagrams a socket gets, in what order, how many it keeps, what a read and a write do with each length, when a
//! read waits, what a signal does to one that waits, and who has a socket after fork, close and exit. `scripts/net.py` starts this as the initial process and is the other end of the cable. Before
//! each step this prints the step's name and waits for a line, so that the script knows when frames may come; what the script sends is written there. This says
//! that all was as it should be; a check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::sync::atomic::{AtomicIsize, AtomicUsize, Ordering::SeqCst};
use user_lib::{
    close, connect, console::getchar, dup, exit, fork, getpid, gettid, kill, read, sigaction, sigreturn, sleep_blocking, thread_create, wait, waittid, write, SignalAction,
    SignalFlags, SIGUSR1,
};

const HOST: u32 = 0x0a00_0202;
const OTHER: u32 = 0x0a00_0203;
const PORT: u16 = 2001;
const FAR: u16 = 4000;
/// More bytes than a datagram has.
static BYTES: [u8; 1473] = {
    let mut bytes = [0; 1473];
    let mut i = 0;
    while i < 1473 {
        bytes[i] = (i * 7 % 251) as u8;
        i += 1;
    }
    bytes
};

fn step(name: &str) {
    println!("step {}", name);
    while getchar() != b'\n' {}
}

fn opened(peer: u32, port: u16, far: u16) -> usize {
    let fd = connect(peer, port, far);
    assert!(fd > 2);
    fd as usize
}

fn gets(fd: usize, expected: &[u8]) {
    let mut buffer = [0; 64];
    let n = read(fd, &mut buffer);
    assert_eq!(n, expected.len() as isize);
    assert_eq!(&buffer[..n as usize], expected);
}

/// A buffer that is not the program's.
fn nowhere() -> &'static mut [u8] {
    // SAFETY: no Rust code reads or writes through the slice; the kernel, which gets its address, refuses it.
    unsafe { core::slice::from_raw_parts_mut((1 << 30) as *mut u8, 6) }
}

fn ended(children: usize) {
    for _ in 0..children {
        let mut code = -1;
        assert!(wait(&mut code) > 0);
        assert_eq!(code, 0);
    }
}

/// A socket gets what comes for its three numbers, and no other does; and each in the order in which it came.
fn matching() {
    let same = opened(HOST, PORT, FAR);
    assert_eq!(same, 3);
    // There is one socket for the same datagrams, and a call that fails takes no descriptor.
    assert_eq!(connect(HOST, PORT, FAR), -1);
    let far = opened(HOST, PORT, FAR + 1);
    let port = opened(HOST, PORT + 1, FAR);
    let peer = opened(OTHER, PORT, FAR);
    assert_eq!((far, port, peer), (4, 5, 6));
    // Nothing has come, so these go to all stations.
    assert_eq!(write(same, b"to all"), 6);
    step("matching");
    gets(peer, b"other host");
    gets(same, b"first");
    gets(same, b"second");
    gets(port, b"other port");
    gets(same, b"third");
    gets(far, b"other far port");
    // These go to the stations that the last datagrams came from.
    assert_eq!(write(same, b"to the last station"), 19);
    assert_eq!(write(peer, b"to the other host"), 17);
    for fd in [same, far, port, peer] {
        assert_eq!(close(fd), 0);
    }
    assert_eq!(read(same, &mut [0]), -1);
    assert_eq!(write(same, b"x"), -1);
}

fn lengths() {
    let fd = opened(HOST, PORT, FAR);
    step("lengths");
    // What the buffer has no room for is gone.
    let mut buffer = [0; 8];
    assert_eq!(read(fd, &mut buffer[..4]), 4);
    assert_eq!(&buffer, b"long\0\0\0\0");
    // An empty datagram is one, and a read of no bytes takes one.
    assert_eq!(read(fd, &mut buffer), 0);
    assert_eq!(read(fd, &mut []), 0);
    // A call with a bad address fails at once, and takes nothing.
    assert_eq!(read(fd, nowhere()), -1);
    gets(fd, b"kept");
    static mut LONGEST: [u8; 1473] = [0; 1473];
    // SAFETY: nobody else uses it.
    let longest = unsafe { &mut *core::ptr::addr_of_mut!(LONGEST) };
    assert_eq!(read(fd, longest), 1472);
    assert_eq!(&longest[..1472], &BYTES[..1472]);
    // One datagram for each write, unless it is too long or not the program's.
    assert_eq!(write(fd, &BYTES), -1);
    assert_eq!(write(fd, nowhere()), -1);
    assert_eq!(write(fd, &[]), 0);
    assert_eq!(write(fd, &BYTES[..1472]), 1472);
    // What comes is sent back as it is, until an empty datagram comes.
    println!("echo");
    loop {
        let n = read(fd, longest);
        assert!(n >= 0);
        if n == 0 {
            break;
        }
        assert_eq!(write(fd, &longest[..n as usize]), n);
    }
    assert_eq!(close(fd), 0);
}

/// A socket keeps 8 datagrams, and 4096 bytes.
fn full() {
    let fd = opened(HOST, PORT, FAR);
    step("eight");
    for i in 0..8 {
        gets(fd, &[b'0' + i]);
    }
    step("after eight");
    gets(fd, b"room again");
    step("bytes");
    let mut buffer = [0; 1];
    // 1400 bytes twice, not a third time, but 1296 more.
    for first in *b"abd" {
        assert_eq!(read(fd, &mut buffer), 1);
        assert_eq!(buffer[0], first);
    }
    step("after bytes");
    gets(fd, b"end");
    // These two stay, and whoever connects next must not find them, though it gets the same socket.
    step("left");
    assert_eq!(close(fd), 0);
    step("closed");
    let again = opened(HOST, PORT, FAR);
    assert_eq!(again, fd);
    step("again");
    gets(again, b"new");
    assert_eq!(close(again), 0);
}

const WAITS: isize = -100;
static ANSWER: AtomicIsize = AtomicIsize::new(WAITS);
static FD: AtomicUsize = AtomicUsize::new(0);

fn reads() -> ! {
    let mut buffer = [0; 64];
    ANSWER.store(read(FD.load(SeqCst), &mut buffer), SeqCst);
    exit(0)
}

/// While one thread waits for a datagram, another computes. Then all wait, and that is no deadlock, since one may come. One without
/// any bytes wakes a thread too. And a socket that is closed keeps nobody waiting.
fn waiting() {
    let fd = opened(HOST, PORT, FAR);
    FD.store(fd, SeqCst);
    let thread = thread_create(reads as usize, 0) as usize;
    sleep_blocking(30);
    assert_eq!(ANSWER.load(SeqCst), WAITS);
    println!("computing");
    let mut rounds = 0u64;
    while ANSWER.load(SeqCst) == WAITS {
        rounds += 1;
    }
    assert!(rounds > 0);
    assert_eq!(ANSWER.load(SeqCst), 4);
    assert_eq!(waittid(thread), 0);
    println!("all wait");
    gets(fd, b"at last");
    println!("once more");
    gets(fd, b"");
    ANSWER.store(WAITS, SeqCst);
    let thread = thread_create(reads as usize, 0) as usize;
    sleep_blocking(30);
    assert_eq!(close(fd), 0);
    assert_eq!(waittid(thread), 0);
    assert_eq!(ANSWER.load(SeqCst), -1);
}

/// How many handlers have run.
static RUNS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn handles(signal: usize) {
    assert_eq!((gettid(), signal), (0, SIGUSR1 as usize));
    RUNS.fetch_add(1, SeqCst);
    sigreturn();
}

/// Sends the process a signal while the main thread waits, and says only later that a datagram may come.
fn signals() -> ! {
    sleep_blocking(30);
    assert_eq!(kill(getpid() as usize, SIGUSR1), 0);
    sleep_blocking(30);
    // A signal wakes nobody, and this thread does not run the handler.
    assert_eq!(RUNS.load(SeqCst), 0);
    println!("signalled");
    exit(0)
}

/// A signal comes while the main thread waits for a datagram. The thread waits on. Once the datagram has come it runs the handler first, and then the read returns the bytes.
fn signalled() {
    let action = SignalAction { handler: handles as usize, mask: SignalFlags::empty() };
    assert_eq!(sigaction(SIGUSR1, Some(&action), Some(&mut SignalAction::default())), 0);
    let fd = opened(HOST, PORT, FAR);
    let thread = thread_create(signals as usize, 0) as usize;
    let mut buffer = [0; 64];
    let n = read(fd, &mut buffer);
    assert_eq!(RUNS.load(SeqCst), 1);
    assert_eq!(&buffer[..n as usize], b"after the signal");
    assert_eq!(waittid(thread), 0);
    assert_eq!(close(fd), 0);
}

/// After fork both processes have the socket. Each datagram goes to one of them, and the socket is there until both have closed it.
fn shared() {
    let ours = opened(HOST, PORT, FAR);
    if fork() == 0 {
        let own = opened(HOST, PORT + 1, FAR);
        // The parent sleeps until both have come.
        gets(own, b"for the child");
        gets(ours, b"for whoever reads first");
        assert_eq!(write(ours, b"from the child"), 14);
        exit(0);
    }
    println!("two processes");
    ended(1);
    // The child's own socket ended with it.
    let own = opened(HOST, PORT + 1, FAR);
    let copy = dup(ours) as usize;
    assert_eq!(close(ours), 0);
    println!("one process");
    gets(copy, b"for the parent");
    gets(own, b"the same numbers");
    assert_eq!(write(copy, b"from the parent"), 15);
    assert_eq!(close(copy), 0);
    assert_eq!(close(own), 0);
}

/// There are 16 sockets, and a process has 16 descriptors.
fn many() {
    for i in 0..13 {
        assert_eq!(connect(HOST, PORT, FAR + i), 3 + i as isize);
    }
    assert_eq!(connect(HOST, PORT, FAR + 13), -1);
    if fork() == 0 {
        for fd in 3..16 {
            assert_eq!(close(fd), 0);
        }
        assert_eq!(connect(HOST, PORT, FAR), -1);
        for i in 0..3 {
            assert_eq!(connect(HOST, PORT, FAR + 13 + i), 3 + i as isize);
        }
        assert_eq!(connect(HOST, PORT, FAR + 16), -1);
        exit(0);
    }
    ended(1);
    for fd in 3..16 {
        assert_eq!(close(fd), 0);
    }
    for _ in 0..40 {
        assert_eq!(close(opened(HOST, PORT, FAR)), 0);
    }
}

#[no_mangle]
pub fn main() -> i32 {
    let fd = connect(HOST, PORT, FAR);
    if fd < 0 {
        // Without the device this is all that a program can find out, and it can find it out again.
        assert_eq!(connect(HOST, PORT, FAR), -1);
        println!("there is no network");
        return 0;
    }
    assert_eq!(close(fd as usize), 0);
    matching();
    lengths();
    full();
    waiting();
    signalled();
    shared();
    many();
    step("end");
    println!("the sockets are as they should be");
    0
}
