//! Looks for events of the keyboard and the mouse as often as it is told to. `scripts/input.py` starts this as the initial process, sends the events, and
//! checks what this prints. A line `look 3` has it call event_get three times and print each answer; `sum 3` has it print how many of the answers are
//! not 0, and their sum; `rest 3` has it sleep so many milliseconds, for which no process runs, and then say its pid and whether more bytes of the console
//! have come; `hold` has it sleep until a byte of the console has come; `end` has it exit.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{console::getchar, getpid, sleep_blocking};

const EVENT_GET: usize = 3000;
const KEY_PRESSED: usize = 3001;

/// One of the two calls, neither of which takes anything.
fn call(id: usize) -> u64 {
    let answer: u64;
    // SAFETY: the call changes no memory.
    unsafe { core::arch::asm!("ecall", lateout("a0") answer, in("a7") id) };
    answer
}

/// Reads a line into `line`, and returns its words before and after the first space.
fn command(line: &mut [u8; 32]) -> (&str, &str) {
    let mut n = 0;
    loop {
        match getchar() {
            b'\n' => break,
            byte => line[n] = byte,
        }
        n += 1;
    }
    let text = core::str::from_utf8(&line[..n]).unwrap();
    text.split_once(' ').unwrap_or((text, ""))
}

#[no_mangle]
pub fn main() -> i32 {
    println!("ready for events");
    loop {
        let mut line = [0; 32];
        match command(&mut line) {
            ("look", times) => {
                for _ in 0..times.parse().unwrap() {
                    println!("event {:016x}", call(EVENT_GET));
                }
            }
            ("sum", times) => {
                let (mut some, mut sum) = (0, 0u64);
                for _ in 0..times.parse().unwrap() {
                    let event = call(EVENT_GET);
                    some += (event != 0) as u64;
                    sum = sum.wrapping_add(event);
                }
                println!("events {} sum {:016x}", some, sum);
            }
            ("rest", time) => {
                sleep_blocking(time.parse().unwrap());
                println!("process {} byte {}", getpid(), call(KEY_PRESSED));
            }
            ("hold", _) => {
                while call(KEY_PRESSED) == 0 {
                    sleep_blocking(10);
                }
            }
            _ => return 0,
        }
        println!("looked");
    }
}
