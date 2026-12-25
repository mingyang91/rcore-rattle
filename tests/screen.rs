//! Draws on the screen, and tries what the kernel must refuse. `scripts/screen.py` starts this as the initial process, tells it what to do, one word a
//! line, and compares what the display shows with what it should. A check that fails says on which line it stands and ends the program. With an
//! argument it is the program that a child starts to see that exec leaves nothing of the screen.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{console::getchar, exec, exit, fork, fstat, get_time, getpid, mmap, munmap, open, pipe, read, sleep_blocking, waitpid, write, OpenFlags, Stat};

const SCREEN: usize = 0xffff_ffff_ff80_0000;
const WIDTH: usize = 1280;
const HEIGHT: usize = 800;
const PAGE: usize = 4096;
/// Two regions that nothing else uses. The first one takes all pages that are left.
const AREA: usize = 0x1000_0000;
const SPARE: usize = 0x3000_0000;

fn check(line: u32, holds: bool) {
    if !holds {
        println!("line {} of screen.rs does not hold", line);
        exit(line as i32);
    }
}

macro_rules! check {
    ($holds:expr) => {
        check(line!(), $holds)
    };
}

fn call(id: usize, a0: usize, a1: usize, a2: usize) -> isize {
    let answer: isize;
    // SAFETY: none of the calls made here changes memory that Rust knows of.
    unsafe { core::arch::asm!("ecall", inlateout("a0") a0 => answer, in("a1") a1, in("a2") a2, in("a7") id) };
    answer
}

fn framebuffer() -> isize {
    call(2000, 0, 0, 0)
}

fn flush() -> isize {
    call(2001, 0, 0, 0)
}

fn pixel(x: usize, y: usize) -> *mut u32 {
    (SCREEN as *mut u32).wrapping_add(y * WIDTH + x)
}

/// Pixel (x, y) of picture n: a triangle, and around it no colour twice. scripts/screen.py computes the same.
fn picture(n: usize, x: usize, y: usize) -> u32 {
    if y >= 100 && y < 700 && 2 * x.abs_diff(WIDTH / 2) <= y - 100 {
        (n * 0x31_4159 % 0x100_0000) as u32
    } else {
        (((y * WIDTH + x) * 0x9e_3779 + n * 0x12_3457) % 0x100_0000) as u32
    }
}

fn draw(n: usize, rows: core::ops::Range<usize>) {
    for y in rows {
        for x in 0..WIDTH {
            // SAFETY: the pixel is on the screen, which this process sees.
            unsafe { pixel(x, y).write_volatile(picture(n, x, y)) };
        }
    }
}

fn shows(n: usize, rows: core::ops::Range<usize>) -> bool {
    // SAFETY: as in draw.
    rows.flat_map(|y| (0..WIDTH).map(move |x| (x, y))).all(|(x, y)| unsafe { pixel(x, y).read_volatile() } == picture(n, x, y))
}

/// What a child that does this exits with.
fn child(work: impl FnOnce()) -> i32 {
    let pid = fork();
    check!(pid >= 0);
    if pid == 0 {
        work();
        exit(0);
    }
    let mut code = 1;
    check!(waitpid(pid as usize, &mut code) == pid);
    code
}

/// The kernel ends a process with this code if it uses an address that it may not.
const FAULT: i32 = -11;

fn touches(address: usize) -> i32 {
    // SAFETY: if the address is not there, the kernel ends the process.
    child(|| unsafe {
        (address as *const u32).read_volatile();
    })
}

/// Maps pages from AREA on until none is left, and returns how many.
fn fill() -> usize {
    let mut n = 0;
    let mut step = 1024;
    while step > 0 {
        if mmap(AREA + n * PAGE, step * PAGE, 3) == 0 {
            n += step;
        } else {
            step /= 2;
        }
    }
    n
}

fn left() -> usize {
    let n = fill();
    check!(munmap(AREA, n * PAGE) == 0);
    n
}

fn begin() {
    check!(framebuffer() == SCREEN as isize);
    check!(framebuffer() == SCREEN as isize);
    // SAFETY: as in draw.
    check!((0..WIDTH * HEIGHT).all(|i| unsafe { pixel(i, 0).read_volatile() } == 0));
}

/// Another process draws the upper half over picture n - 1, and this one the lower half.
fn both(n: usize) {
    let code = child(|| {
        // The child has nothing of what its parent sees until it asks, and then it sees what is there.
        check!(touches(SCREEN) == FAULT);
        check!(framebuffer() == SCREEN as isize);
        check!(shows(n - 1, 0..HEIGHT));
        draw(n, 0..HEIGHT / 2);
        check!(flush() == 0);
    });
    check!(code == 0);
    check!(shows(n, 0..HEIGHT / 2) && shows(n - 1, HEIGHT / 2..HEIGHT));
}

/// The kernel takes no address of the screen for a buffer or a name, and maps and unmaps nothing there.
fn refusals() {
    check!(write(1, unsafe { core::slice::from_raw_parts(SCREEN as *const u8, 8) }) == -1);
    let file = open("filea\0", OpenFlags::RDONLY);
    check!(file >= 0);
    check!(call(63, file as usize, SCREEN, 8) == -1);
    check!(call(80, file as usize, SCREEN, 0) == -1);
    check!(call(169, SCREEN, 0, 0) == -1);
    check!(call(59, SCREEN, 0, 0) == -1);
    check!(call(56, usize::MAX - 99, SCREEN, 0) == -1);
    check!(call(221, SCREEN, 0, 0) == -1);
    check!(call(400, SCREEN, 0, 0) == -1);
    check!(mmap(SCREEN, PAGE, 3) == -1);
    check!(mmap(SCREEN + 1000 * PAGE, PAGE, 3) == -1);
    check!(munmap(SCREEN, PAGE) == -1);
    // The same calls with memory of the process.
    let (mut bytes, mut stat, mut ends) = ([0; 8], Stat::new(), [0; 2]);
    check!(read(file as usize, &mut bytes) == 8 && &bytes == b"[0000][0");
    check!(fstat(file as usize, &mut stat) == 0 && pipe(&mut ends) == 0 && get_time() >= 0);
}

fn faults() {
    let end = SCREEN + 1000 * PAGE;
    let asks = |address: usize| child(|| {
        check!(framebuffer() == SCREEN as isize);
        check!(touches(address) == FAULT);
        // SAFETY: as in touches.
        unsafe { (address as *const u32).read_volatile() };
    });
    // The last pixel is there, and nothing before the first or after the last page.
    check!(asks(end - 4) == 0);
    check!(asks(end) == FAULT);
    check!(asks(SCREEN - 4) == FAULT);
    // It is no code.
    check!(child(|| {
        check!(framebuffer() == SCREEN as isize);
        // SAFETY: the kernel ends the process.
        unsafe { core::arch::asm!("jr {}", in(reg) SCREEN, options(noreturn)) }
    }) == FAULT);
}

/// The two frames for the tables, and nothing else, come and go with the process.
fn frames() {
    let before = left();
    for round in 0..24 {
        check!(child(|| {
            check!(framebuffer() == SCREEN as isize && flush() == 0);
            if round % 4 < 2 {
                let what = if round % 4 == 0 { "after\0" } else { "blind\0" };
                exec("screen\0", &["screen\0".as_ptr(), what.as_ptr(), core::ptr::null()]);
                exit(1);
            }
            if round % 4 == 3 {
                // SAFETY: the kernel ends the process.
                unsafe { (SCREEN as *const u32).wrapping_sub(1).read_volatile() };
            }
        }) == if round % 2 == 1 { FAULT } else { 0 });
        check!(left() == before);
    }
    check!(child(|| {
        let before = left();
        check!(framebuffer() == SCREEN as isize && left() == before - 2);
        check!(framebuffer() == SCREEN as isize && left() == before - 2);
    }) == 0);
    // No frame is left, one, and two.
    check!(child(|| {
        check!(mmap(SPARE, 3 * PAGE, 3) == 0);
        let area = fill();
        let mut spare = 3;
        while mmap(SPARE + spare * PAGE, PAGE, 3) == 0 {
            spare += 1;
        }
        check!(framebuffer() == -1);
        check!(munmap(SPARE, PAGE) == 0 && framebuffer() == -1);
        check!(mmap(SPARE, PAGE, 3) == 0 && mmap(SPARE + spare * PAGE, PAGE, 3) == -1);
        check!(munmap(SPARE, PAGE) == 0 && munmap(SPARE + PAGE, PAGE) == 0);
        check!(framebuffer() == SCREEN as isize && mmap(SPARE, PAGE, 3) == -1);
        check!(area > 0 && flush() == 0);
    }) == 0);
    check!(left() == before);
}

/// Bytes come from the console while the screen is drawn on. They show nothing of it, they change nothing there, and the calls of the screen take none of
/// them. The key says that the picture before the flush has been looked at.
fn bytes() {
    draw(4, 0..HEIGHT);
    println!("type");
    while call(3001, 0, 0, 0) == 0 {}
    check!(framebuffer() == SCREEN as isize && shows(4, 0..HEIGHT));
    println!("typed");
    while call(3000, 0, 0, 0) == 0 {}
    check!(flush() == 0 && call(3001, 0, 0, 0) == 1);
    check!(b"byte".iter().all(|&byte| getchar() == byte) && call(3001, 0, 0, 0) == 0);
}

/// Without a display both calls fail, and no process sees the screen.
fn nothing() {
    let before = left();
    check!(framebuffer() == -1 && flush() == -1);
    check!(framebuffer() == -1 && flush() == -1);
    check!(touches(SCREEN) == FAULT);
    check!(left() == before);
}

/// What runs after exec: the screen is there once it is asked for, and as it was.
fn after() -> i32 {
    let mark = 0x5a_5a5a;
    check!(framebuffer() == SCREEN as isize);
    // SAFETY: as in draw.
    unsafe {
        let was = pixel(0, 0).read_volatile();
        pixel(0, 0).write_volatile(mark);
        check!(pixel(0, 0).read_volatile() == mark);
        pixel(0, 0).write_volatile(was);
    }
    0
}

#[no_mangle]
pub fn main(argc: usize, argv: &[&str]) -> i32 {
    if argc > 1 {
        if argv[1] == "blind" {
            // SAFETY: the kernel ends the process, which never asked for the screen.
            unsafe { (SCREEN as *const u32).read_volatile() };
        }
        return after();
    }
    println!("ready to draw");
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
        match core::str::from_utf8(&line[..n]).unwrap() {
            "begin" => begin(),
            "one" => {
                draw(1, 0..HEIGHT);
                check!(flush() == 0);
            }
            // Nobody asks the display to show this one before `flush`.
            "two" => {
                draw(2, 0..HEIGHT);
                check!(getpid() == 1);
                // Every process waits, and the kernel with them.
                sleep_blocking(20);
                check!(shows(2, 0..HEIGHT));
            }
            "flush" => check!(flush() == 0),
            "child" => both(3),
            "rest" => {
                draw(3, HEIGHT / 2..HEIGHT);
                check!(flush() == 0);
            }
            "refusals" => refusals(),
            "faults" => faults(),
            "frames" => frames(),
            "same" => check!(shows(3, 0..HEIGHT) && flush() == 0),
            "event" => println!("event {:016x}", call(3000, 0, 0, 0)),
            "bytes" => bytes(),
            "nothing" => nothing(),
            _ => return 0,
        }
        println!("did it");
    }
}
