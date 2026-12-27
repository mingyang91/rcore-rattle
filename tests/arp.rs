//! Passes the time as it is told to, while the network device takes frames and the kernel answers them. `scripts/net.py` starts this as the initial process,
//! sends the frames, and checks what comes back. After a line `compute` this computes until another byte of the console has come, so that every frame interrupts
//! it; after `sleep` it sleeps instead, a tick of the timer after the other. While it waits for a line, no process runs. `end` has it exit.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{console::getchar, sleep_blocking};

const KEY_PRESSED: usize = 3001;

fn key_pressed() -> bool {
    let answer: usize;
    // SAFETY: the call changes no memory.
    unsafe { core::arch::asm!("ecall", lateout("a0") answer, in("a7") KEY_PRESSED) };
    answer != 0
}

/// Counts to 100000, with the count in a register and the sum of what was counted in another. An interrupt that lost a register would change the sum.
fn count() {
    let mut sum = 0u64;
    for i in 0..100_000u64 {
        sum += core::hint::black_box(i);
    }
    assert_eq!(sum, 4_999_950_000);
}

#[no_mangle]
pub fn main() -> i32 {
    println!("ready for frames");
    loop {
        // The first byte says which line it is.
        let first = getchar();
        while getchar() != b'\n' {}
        match first {
            b'c' => {
                println!("computing");
                while !key_pressed() {
                    count();
                }
            }
            b's' => {
                println!("sleeping");
                while !key_pressed() {
                    sleep_blocking(10);
                }
            }
            _ => return 0,
        }
    }
}
