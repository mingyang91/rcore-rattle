//! The main thread exits while another thread of its process sleeps and a third keeps running. The process ends with it, so
//! neither gets to say anything more. scripts/run-qemu.sh starts this as the initial process, whose end stops the machine.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{exit, sleep_blocking, thread_create, yield_};

fn sleeper() -> ! {
    println!("sleeper begins");
    sleep_blocking(1000);
    println!("woke too late");
    exit(1)
}

fn runner() -> ! {
    println!("runner begins");
    loop {
        yield_();
    }
}

#[no_mangle]
fn main() -> i32 {
    assert_eq!(thread_create(sleeper as usize, 0), 1);
    assert_eq!(thread_create(runner as usize, 0), 2);
    sleep_blocking(100);
    println!("main thread exits");
    0
}
