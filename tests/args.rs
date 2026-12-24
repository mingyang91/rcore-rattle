//! The arguments of exec: how many and how long they may be, where they may stand, and what the new program finds on its stack.
//! `scripts/run-qemu.sh` starts this as the initial process. For each case a child starts this program again, with the name of the case as
//! the first argument, and the program that starts checks everything from its stack pointer up.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{exit, fork, getpid, mmap, waitpid};

const ME: &str = "args\0";
const PAGE: usize = 4096;
/// Pages that the test maps, far above its heap.
const AREA: usize = 0x1000_0000;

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

fn exec(argv: usize) -> isize {
    let answer: isize;
    // SAFETY: the call returns only if it has changed nothing but a0.
    unsafe { core::arch::asm!("ecall", inlateout("a0") ME.as_ptr() => answer, in("a1") argv, in("a7") 221) };
    answer
}

/// Runs exec with the strings at `argv` in a child, and returns what the child exits with: what the new program does, or -1 after
/// an exec that failed and left the child as it was.
fn run(argv: usize) -> i32 {
    let pid = fork();
    if pid == 0 {
        let here = 0x5a5a_5a5a_usize;
        let answer = exec(argv);
        check!(core::hint::black_box(here) == 0x5a5a_5a5a);
        exit(answer as i32);
    }
    let mut code = 0;
    check!(waitpid(pid as usize, &mut code) == pid);
    code
}

/// The strings at the start of AREA, and their addresses behind them.
struct Strings {
    bytes: usize,
    n: usize,
}

const TABLE: usize = AREA + 2 * PAGE;

impl Strings {
    fn new() -> Self {
        Strings { bytes: 0, n: 0 }
    }

    /// Adds `length` times `letter` and a 0.
    fn add(&mut self, letter: u8, length: usize) {
        let at = AREA + self.bytes;
        for i in 0..length {
            put(at + i, letter);
        }
        self.name(at, length);
    }

    /// Adds `text`.
    fn say(&mut self, text: &str) {
        let at = AREA + self.bytes;
        for (i, byte) in text.bytes().enumerate() {
            put(at + i, byte);
        }
        self.name(at, text.len());
    }

    fn name(&mut self, at: usize, length: usize) {
        put(at + length, 0);
        word(TABLE + 8 * self.n, at);
        word(TABLE + 8 * self.n + 8, 0);
        self.bytes += length + 1;
        self.n += 1;
    }
}

fn put(at: usize, byte: u8) {
    // SAFETY: the tests write only to the pages that `main` has mapped.
    unsafe { (at as *mut u8).write_volatile(byte) }
}

fn word(at: usize, value: usize) {
    for (i, byte) in value.to_le_bytes().iter().enumerate() {
        put(at + i, *byte);
    }
}

fn read(at: usize) -> usize {
    // SAFETY: a program may read its stack up to the top, and `at` is a multiple of 8.
    unsafe { (at as *const usize).read_volatile() }
}

/// The stack pointer, and the top of the stack, which ends with a page.
fn stack() -> (usize, usize) {
    let sp: usize;
    // SAFETY: it only copies the stack pointer.
    unsafe { core::arch::asm!("mv {}, sp", out(reg) sp) };
    (sp, sp / PAGE * PAGE + PAGE)
}

/// The lower one of the stack's two pages is zero: no arguments reach down to it, and no function here has yet.
fn clean(top: usize) {
    for at in (top - 2 * PAGE..top - PAGE).step_by(8) {
        check!(read(at) == 0);
    }
}

/// The program that was started looks at what it finds. The strings lie one below the other, the first one highest, and right above
/// it stand their addresses and a 0, up to the top of the stack.
fn started(argv: &[&str]) {
    let argc = argv.len();
    let (sp, end) = stack();
    clean(end);
    // The frames of functions are multiples of 16, so this says it of the stack pointer at the start.
    check!(sp % 16 == 0);
    let table = argv[0].as_ptr() as usize + argv[0].len() + 1;
    let top = table + 8 * (argc + 1);
    check!(top == end);
    check!(read(top - 8) == 0);
    let mut below = table;
    for (i, arg) in argv.iter().enumerate() {
        let at = arg.as_ptr() as usize;
        below -= arg.len() + 1;
        check!(at == below);
        // `read` wants a multiple of 8, and the table is one because the top is.
        check!(read(table + 8 * i) == at);
    }
    check!(sp <= below / 16 * 16);
    for at in below / 16 * 16..below {
        // SAFETY: these bytes are below the strings, on the same stack.
        check!(unsafe { (at as *const u8).read_volatile() } == 0);
    }
    let same = |arg: &str, letter: u8, length: usize| arg.len() == length && arg.bytes().all(|byte| byte == letter);
    match argv[0] {
        "one" => check!(argc == 1),
        "text" => check!(argc == 2 && argv[1] == "参数"),
        "many" => {
            check!(argc == 32);
            for (i, arg) in argv.iter().enumerate().skip(1) {
                check!(same(arg, b'a' + i as u8 % 26, i));
            }
        }
        // 5 + 2043 bytes with their 0s.
        "full" => check!(argc == 2 && same(argv[1], b'f', 2042)),
        "both" => check!(argc == 3 && same(argv[1], b'x', 1000) && argv[2].is_empty()),
        _ => check!(false),
    }
}

#[no_mangle]
pub fn main(argc: usize, argv: &[&str]) -> i32 {
    // The same code runs up to here however the program starts, so `sp` is as far below the first stack pointer each time.
    let (sp, top) = stack();
    if argc > 0 {
        started(argv);
        return 0;
    }
    if getpid() != 1 {
        // Without arguments the 0 that ends their addresses stands at the top, and 8 zeros below it.
        clean(top);
        check!(read(top - 8) == 0 && read(top - 16) == 0);
        return (top - sp) as i32;
    }
    // The kernel starts the initial process with the stack pointer at the top, and exec one without arguments 16 bytes below it.
    let none = (top - sp) as i32 + 16;
    check!(mmap(AREA, 3 * PAGE, 3) == 0);

    // No arguments, and one.
    word(TABLE, 0);
    check!(run(TABLE) == none);
    let mut one = Strings::new();
    one.say("one");
    check!(run(TABLE) == 0);
    // A string that the program may only read, since it is a constant of it.
    word(TABLE, "one\0".as_ptr() as usize);
    check!(run(TABLE) == 0);
    // The bytes of a string are copied as they are, also those that are no ASCII.
    let mut text = Strings::new();
    text.say("text");
    text.say("参数");
    check!(run(TABLE) == 0);
    word(TABLE, "one\0".as_ptr() as usize);
    word(TABLE + 8, 0);
    // The table may stand anywhere, also across two pages and up to the last byte of the last one.
    let string = read(TABLE);
    for at in [TABLE + 3, TABLE - 5, TABLE - 8, AREA + 3 * PAGE - 16] {
        word(at, string);
        word(at + 8, 0);
        check!(run(at) == 0);
    }
    // But all of it must be there: here its 0 is not.
    word(AREA + 3 * PAGE - 8, string);
    check!(run(AREA + 3 * PAGE - 8) == -1);
    check!(run(AREA + 3 * PAGE - 4) == -1);

    // 32 arguments and not 33.
    let mut many = Strings::new();
    many.say("many");
    for i in 1..32 {
        many.add(b'a' + i as u8 % 26, i);
    }
    check!(run(TABLE) == 0);
    many.add(b'z', 1);
    check!(run(TABLE) == -1);

    // 2048 bytes and not 2049, in two strings and in one.
    let mut full = Strings::new();
    full.say("full");
    full.add(b'f', 2042);
    check!(full.bytes == 2048);
    check!(run(TABLE) == 0);
    let mut over = Strings::new();
    over.say("full");
    over.add(b'f', 2043);
    check!(run(TABLE) == -1);
    let mut alone = Strings::new();
    alone.add(b'f', 2048);
    check!(run(TABLE) == -1);

    // A string across two pages, and an empty one.
    let mut both = Strings::new();
    both.say("both");
    both.bytes = PAGE - 500;
    both.add(b'x', 1000);
    both.say("");
    check!(run(TABLE) == 0);

    // A string without an end: its last byte is the last one that is mapped.
    let last = AREA + 3 * PAGE - 1;
    put(last, b'n');
    word(TABLE, last);
    word(TABLE + 8, 0);
    check!(run(TABLE) == -1);
    // Strings and tables where the program has no memory, or none that it may read.
    for at in [AREA + 3 * PAGE, 0x8020_0000, 1 << 38, usize::MAX - 7, usize::MAX] {
        word(TABLE, at);
        check!(run(TABLE) == -1);
        check!(run(at) == -1);
    }
    // Address 0 is like any other. The start of the program is there, whose code is no list of strings.
    check!(run(0) == -1);

    println!("exec arguments test passed");
    0
}
