//! What a read of a file does while the block that it needs first is on its way from the disk, and what others may do meanwhile. `scripts/reads.py` starts
//! this as the initial process on a slow disk and types the names of the parts, one at a time; `end` has it exit. A part is over when it prints `done`; a
//! check that fails ends the program with the number of its line. Every block of a file has one number 64 times, which says the file, how often the file was
//! written before, and which block it is. A file has more blocks than the kernel's cache has entries, so who reads all of it reads from the disk.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use core::convert::TryInto;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use user_lib::{
    close, console::getchar, exec, exit, fork, get_time, kill, open, pipe, read, sigaction, sigreturn, sleep_blocking, thread_create, unlink,
    waitpid, waittid, write, yield_, OpenFlags, SignalAction, SignalFlags, SIGUSR1,
};

const BLOCK: usize = 512;
const BLOCKS: usize = 24;
const NAMES: [&str; 5] = ["reads0\0", "reads1\0", "reads2\0", "reads3\0", "reads4\0"];
const OTHER: &str = "reads5\0";
const NEW: OpenFlags = OpenFlags::from_bits_truncate(1 << 9 | 1);
/// How often a part tries again if a read was over before what should happen during it.
const TRIES: usize = 40;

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

fn number(file: usize, version: u64, block: usize) -> u64 {
    0x7265_6164_0000_0000 | (file as u64) << 24 | version << 8 | block as u64
}

fn version(number: u64) -> u64 {
    number >> 8 & 0xffff
}

fn opened(name: &str, flags: OpenFlags) -> usize {
    let fd = open(name, flags);
    check!(fd > 2);
    fd as usize
}

fn writes(fd: usize, number: u64) {
    let mut bytes = [0; BLOCK];
    for word in bytes.chunks_exact_mut(8) {
        word.copy_from_slice(&number.to_le_bytes());
    }
    check!(write(fd, &bytes) == BLOCK as isize);
}

fn makes(name: &str, file: usize) {
    let fd = opened(name, NEW);
    for block in 0..BLOCKS {
        writes(fd, number(file, 0, block));
    }
    check!(close(fd) == 0);
}

/// What the read of one block returns, and the number in it.
fn next(fd: usize) -> (isize, u64) {
    let mut bytes = [0x5a; BLOCK];
    let answer = read(fd, &mut bytes);
    let number = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    check!(bytes.chunks_exact(8).all(|word| word == number.to_le_bytes()));
    check!(answer == BLOCK as isize || number == 0x5a5a_5a5a_5a5a_5a5a);
    (answer, number)
}

const WHOLE: isize = BLOCK as isize;

/// Reads a whole file in pieces that are no blocks, so that some begin in one block and end in another.
fn holds(file: usize) {
    let fd = opened(NAMES[file], OpenFlags::RDONLY);
    let mut at = 0;
    let mut bytes = [0; 200];
    while at < BLOCK * BLOCKS {
        let more = read(fd, &mut bytes);
        check!(more == (BLOCK * BLOCKS - at).min(bytes.len()) as isize);
        for byte in &bytes[..more as usize] {
            check!(*byte == number(file, 0, at / BLOCK).to_le_bytes()[at % 8]);
            at += 1;
        }
    }
    check!(read(fd, &mut bytes) == 0);
    check!(close(fd) == 0);
}

/// waitpid, which returns at once.
fn ended(child: isize, code: &mut i32) -> isize {
    let answer: isize;
    // SAFETY: the kernel writes the four bytes of `code` and nothing else.
    unsafe { core::arch::asm!("ecall", inlateout("a0") child => answer, in("a1") code as *mut i32, in("a7") 260) };
    answer
}

fn ends(child: isize, code: i32) {
    let mut ended = 0x5a5a;
    check!(child > 0 && waitpid(child as usize, &mut ended) == child && ended == code);
}

/// A process that reads the file a block at a time, and then prints when each read began and when it ended. `scripts/reads.py` compares the times with what
/// the others did meanwhile.
fn reading(file: usize) -> isize {
    let child = fork();
    if child == 0 {
        let fd = opened(NAMES[file], OpenFlags::RDONLY);
        let mut times = [(0, 0); 12];
        for (block, times) in times.iter_mut().enumerate() {
            let start = get_time();
            check!(next(fd) == (WHOLE, number(file, 0, block)));
            *times = (start, get_time());
        }
        for (start, end) in times.iter() {
            println!("read {} {}", start, end);
        }
        exit(0);
    }
    child
}

/// One process reads while another one computes, which prints each time that it stood still for 20 ms or more.
fn computes() {
    let child = reading(0);
    let mut stood = [(0, 0); 400];
    let mut n = 0;
    let mut last = get_time();
    let mut code = 0x5a5a;
    while ended(child, &mut code) == -2 {
        let now = get_time();
        if now - last >= 20 {
            check!(n < stood.len());
            stood[n] = (last, now);
            n += 1;
        }
        last = now;
    }
    check!(code == 0);
    for (start, end) in stood[..n].iter() {
        println!("still {} {}", start, end);
    }
}

const SCREEN: *mut u32 = 0xffff_ffff_ff80_0000 as *mut u32;
const PIXELS: usize = 1280 * 800;

/// framebuffer (2000) or framebuffer_flush (2001).
fn screen(id: usize) -> isize {
    let answer: isize;
    // SAFETY: neither call changes memory that Rust knows of.
    unsafe { core::arch::asm!("ecall", out("a0") answer, in("a7") id) };
    answer
}

/// When the display showed each of the first pictures.
static FLUSHED: [AtomicU64; 8000] = [const { AtomicU64::new(0) }; 8000];

/// One process reads while another one draws one picture after the other, and has the display show each.
fn draws() {
    check!(screen(2000) == SCREEN as isize);
    let child = reading(1);
    let mut n = 0;
    let mut code = 0x5a5a;
    while ended(child, &mut code) == -2 {
        for i in 0..PIXELS {
            // SAFETY: the pixel is on the screen, which this process sees.
            unsafe { SCREEN.add(i).write_volatile(((i * 0x9e_3779 + (n + 1) * 0x12_3457) % 0x100_0000) as u32) };
        }
        check!(screen(2001) == 0);
        if n < FLUSHED.len() {
            FLUSHED[n].store(get_time() as u64, SeqCst);
        }
        n += 1;
    }
    check!(code == 0);
    println!("drew {}", n);
    for time in FLUSHED.iter().take(n) {
        println!("flushed {}", time.load(SeqCst));
    }
}

static HANDLED: AtomicU64 = AtomicU64::new(0);

extern "C" fn handles(_: usize) {
    HANDLED.fetch_add(1, SeqCst);
    sigreturn();
}

/// A process reads, and another one sends it a signal every 10 ms, which it handles. Each read gets what is in the file all the same.
fn signals() {
    let child = fork();
    if child == 0 {
        let action = SignalAction { handler: handles as usize, mask: SignalFlags::empty() };
        check!(sigaction(SIGUSR1, Some(&action), Some(&mut SignalAction::default())) == 0);
        let fd = opened(NAMES[4], OpenFlags::RDONLY);
        let mut during = 0;
        for block in 0..12 {
            let before = HANDLED.load(SeqCst);
            check!(next(fd) == (WHOLE, number(4, 0, block)));
            during += (HANDLED.load(SeqCst) > before) as i32;
        }
        println!("handled {}", during);
        exit(0);
    }
    let mut code = 0x5a5a;
    while ended(child, &mut code) == -2 {
        check!(kill(child as usize, SIGUSR1) == 0);
        sleep_blocking(10);
    }
    check!(code == 0);
}

/// More processes read at once than the driver has requests, each another file.
fn crowd() {
    let mut children = [0; NAMES.len()];
    for (file, child) in children.iter_mut().enumerate() {
        *child = fork();
        if *child == 0 {
            holds(file);
            holds((file + 1) % NAMES.len());
            exit(0);
        }
    }
    for child in children {
        ends(child, 0);
    }
}

/// Whether the reading thread has begun, and whether it has its answer.
static BEGAN: AtomicBool = AtomicBool::new(false);
static OVER: AtomicBool = AtomicBool::new(false);
static ANSWER: AtomicU64 = AtomicU64::new(0);

/// Reads one block, and exits with what the read returns.
fn reader(fd: usize) -> ! {
    BEGAN.store(true, SeqCst);
    let (answer, number) = next(fd);
    OVER.store(true, SeqCst);
    ANSWER.store(number, SeqCst);
    exit(answer as i32)
}

/// Starts a thread that reads the first block of the descriptor's file, and has the rest done while it waits. Returns what the read returned and the number
/// that it got.
fn during(fd: usize, rest: impl FnOnce()) -> (isize, u64) {
    BEGAN.store(false, SeqCst);
    OVER.store(false, SeqCst);
    let thread = thread_create(reader as usize, fd);
    check!(thread > 0);
    while !BEGAN.load(SeqCst) {}
    // Its time slice ends, and it is in the call.
    sleep_blocking(1);
    rest();
    (waittid(thread as usize), ANSWER.load(SeqCst))
}

/// While a read waits for a block of a file, the file loses its name, or its contents, and the block goes to another file.
fn cut() {
    let (mut unlinked, mut emptied) = (0, 0);
    for _ in 0..TRIES {
        makes(NAMES[2], 2);
        let fd = opened(NAMES[2], OpenFlags::RDONLY);
        let mut waits = false;
        let read = during(fd, || {
            check!(unlink(NAMES[2]) == 0);
            waits = !OVER.load(SeqCst);
            makes(OTHER, 5);
        });
        // It is open, so its blocks are not free.
        check!(read == (WHOLE, number(2, 0, 0)));
        unlinked += waits as usize;
        check!(close(fd) == 0);

        makes(NAMES[2], 2);
        let fd = opened(NAMES[2], OpenFlags::RDONLY);
        let read = during(fd, || {
            check!(close(opened(NAMES[2], NEW)) == 0);
            makes(OTHER, 5);
        });
        // If the read is over later, the file ends where it starts. It never gets what the other file has in that block.
        check!(read.0 == 0 || read == (WHOLE, number(2, 0, 0)));
        emptied += (read.0 == 0) as usize;
        check!(next(fd).0 == 0);
        check!(close(fd) == 0);
        check!(unlink(OTHER) == 0);
        if unlinked > 0 && emptied > 0 {
            makes(NAMES[2], 2);
            return;
        }
    }
    check!(false);
}

/// The descriptor is closed while a read waits, so the read fails.
fn shut() {
    for _ in 0..TRIES {
        makes(NAMES[2], 2);
        let fd = opened(NAMES[2], OpenFlags::RDONLY);
        let read = during(fd, || check!(close(fd) == 0));
        check!(read.0 == -1 || read == (WHOLE, number(2, 0, 0)));
        if read.0 == -1 {
            return;
        }
    }
    check!(false);
}

/// The versions of each block of the second file: the last one whose write returned, and the last one whose write began.
static WROTE: [AtomicU64; BLOCKS] = [const { AtomicU64::new(0) }; BLOCKS];
static WRITES: [AtomicU64; BLOCKS] = [const { AtomicU64::new(0) }; BLOCKS];
static ENOUGH: AtomicBool = AtomicBool::new(false);

fn writer(_: usize) -> ! {
    let mut version = 0;
    while !ENOUGH.load(SeqCst) {
        version += 1;
        let fd = opened(NAMES[1], OpenFlags::WRONLY);
        for block in 0..BLOCKS {
            WRITES[block].store(version, SeqCst);
            writes(fd, number(1, version, block));
            WROTE[block].store(version, SeqCst);
        }
        check!(close(fd) == 0);
    }
    exit(0)
}

/// One thread reads a file while another one writes the same blocks. What a read gets is whole, not older than the last write that had returned when the
/// read began, and not newer than the last one that had begun when it was over.
fn mixed() {
    makes(NAMES[1], 1);
    for block in 0..BLOCKS {
        WROTE[block].store(0, SeqCst);
        WRITES[block].store(0, SeqCst);
    }
    ENOUGH.store(false, SeqCst);
    let thread = thread_create(writer as usize, 0);
    check!(thread > 0);
    let mut both = 0;
    for _ in 0..TRIES {
        let fd = opened(NAMES[1], OpenFlags::RDONLY);
        for block in 0..BLOCKS {
            let wrote = WROTE[block].load(SeqCst);
            let (answer, got) = next(fd);
            let writes = WRITES[block].load(SeqCst);
            check!(answer == WHOLE && got == number(1, version(got), block));
            check!(wrote <= version(got) && version(got) <= writes);
            both += (writes > wrote) as usize;
        }
        check!(close(fd) == 0);
        if both >= 8 {
            break;
        }
    }
    check!(both >= 8);
    ENOUGH.store(true, SeqCst);
    check!(waittid(thread as usize) == 0);
    makes(NAMES[1], 1);
}

/// The pipe that `tells` writes to, how many reads it has begun, and when the last of them began.
static OUT: AtomicU64 = AtomicU64::new(0);
static READS: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

/// Reads a file block by block. It writes the time to the pipe before each read and after it.
fn tells(fd: usize) -> ! {
    let tell = |now: isize| check!(write(OUT.load(SeqCst) as usize, &now.to_le_bytes()) == 8);
    loop {
        let start = get_time();
        tell(start);
        LAST.store(start as u64, SeqCst);
        READS.fetch_add(1, SeqCst);
        next(fd);
        tell(get_time());
    }
}

/// The next time that `tells` wrote, unless the pipe is empty and nobody can write any more.
fn told(fd: usize) -> Option<isize> {
    let mut bytes = [0; 8];
    let answer = read(fd, &mut bytes);
    check!(answer == 8 || answer == 0);
    (answer == 8).then(|| isize::from_le_bytes(bytes))
}

/// Lets the others run for 2 ms, and then says how long ago that was.
fn later(start: isize) -> isize {
    let now = get_time();
    while get_time() < now + 2 {
        yield_();
    }
    get_time() - start
}

/// Processes are killed, or end with their main threads, while a thread waits for a block. There are more of them than the driver has requests. Each ends
/// 2 ms after its thread began the fourth read, as even a slow disk may answer the first one at once. It prints in how many of them the block was still on
/// its way then: the thread was in the read, and had been for less than half as long as the read before took. `scripts/reads.py` says how many that must be.
fn gone() {
    let mut waited = 0;
    for i in 0..12 {
        let mut fds = [0; 2];
        check!(pipe(&mut fds) == 0);
        let child = fork();
        if child == 0 {
            OUT.store(fds[1] as u64, SeqCst);
            check!(thread_create(tells as usize, opened(NAMES[i % NAMES.len()], OpenFlags::RDONLY)) > 0);
            if i % 3 == 0 {
                while READS.load(SeqCst) < 4 {
                    yield_();
                }
                let start = LAST.load(SeqCst) as isize;
                exit(later(start) as i32);
            }
            // Whole blocks, for which the kernel never watches the disk itself, so the others run at once; and not of the next child's file, which should
            // not be in the cache.
            loop {
                let fd = opened(NAMES[(i + 3) % NAMES.len()], OpenFlags::RDONLY);
                while next(fd).0 == WHOLE {}
                check!(close(fd) == 0);
            }
        }
        check!(close(fds[1]) == 0);
        // Four reads begin and three are over.
        let times = [0; 7].map(|_| told(fds[0]).unwrap());
        let mut late = -1;
        if i % 3 == 0 {
            check!(waitpid(child as usize, &mut late) == child);
        } else {
            late = later(times[6]) as i32;
            check!(kill(child as usize, 9) == 0);
            ends(child, -9);
        }
        check!(late >= 2);
        waited += (told(fds[0]).is_none() && 2 * late < (times[5] - times[4]) as i32) as usize;
        check!(close(fds[0]) == 0);
    }
    println!("waited {}", waited);
    crowd();
}

/// `exec` reads a program from the disk without giving up the hart, while others wait for their blocks.
fn programs() {
    let mut children = [0; 4];
    for (file, child) in children.iter_mut().enumerate() {
        *child = fork();
        if *child == 0 {
            for _ in 0..3 {
                holds(file);
            }
            exit(0);
        }
    }
    let mut n = 0;
    let mut done = [false; 4];
    // At least two programs, and as many as it takes until all have read their files.
    while n < 2 || done.iter().any(|done| !done) {
        let child = fork();
        if child == 0 {
            exec("ch2b_hello_world\0", &[core::ptr::null()]);
            exit(1);
        }
        ends(child, 0);
        n += 1;
        for (child, done) in children.iter().zip(done.iter_mut()) {
            let mut code = 0;
            if !*done && ended(*child, &mut code) != -2 {
                check!(code == 0);
                *done = true;
            }
        }
    }
    println!("{} programs", n);
}

/// The disk cannot read block 3 of the first file, so every read of it fails. It fails once at block 5 of the second, and the kernel, which asks again, gets it.
/// Others read meanwhile, and get what is there.
fn errors() {
    let child = fork();
    if child == 0 {
        let children = [2, 3, 4].map(|file| {
            let child = fork();
            if child == 0 {
                for _ in 0..3 {
                    holds(file);
                }
                exit(0);
            }
            child
        });
        for child in children {
            ends(child, 0);
        }
        exit(0);
    }
    let fd = opened(NAMES[0], OpenFlags::RDONLY);
    for block in 0..3 {
        check!(next(fd) == (WHOLE, number(0, 0, block)));
    }
    for _ in 0..20 {
        check!(next(fd).0 == -1);
    }
    check!(close(fd) == 0);
    let fd = opened(NAMES[1], OpenFlags::RDONLY);
    for block in 0..BLOCKS {
        check!(next(fd) == (WHOLE, number(1, 0, block)));
    }
    check!(close(fd) == 0);
    ends(child, 0);
}

#[no_mangle]
pub fn main() -> i32 {
    println!("ready to read");
    loop {
        let mut line = [0; 16];
        let mut n = 0;
        loop {
            match getchar() {
                b'\n' => break,
                byte => line[n] = byte,
            }
            n += 1;
        }
        match &line[..n] {
            b"make" => {
                for (file, name) in NAMES.iter().enumerate() {
                    makes(name, file);
                }
            }
            b"computes" => computes(),
            b"draws" => draws(),
            b"signals" => signals(),
            b"crowd" => crowd(),
            b"cut" => cut(),
            b"shut" => shut(),
            b"mixed" => mixed(),
            b"gone" => gone(),
            b"programs" => programs(),
            b"errors" => errors(),
            _ => return 0,
        }
        println!("done");
    }
}
