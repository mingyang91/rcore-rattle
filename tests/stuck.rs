//! The main thread and two others wait for each other for ever: for a mutex, a semaphore and a condition variable. As long as one of
//! them sleeps, there is hope, and then the kernel reports that none is left and stops the machine. They have a file open that has no
//! name any more, and `scripts/run-qemu.sh`, which starts this twice as the initial process, sees that the second boot frees it.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{
    condvar_create, condvar_wait, mutex_blocking_create, mutex_lock, open, semaphore_create, semaphore_down, sleep_blocking, thread_create, unlink,
    write, OpenFlags,
};

fn holds() -> ! {
    mutex_lock(0);
    semaphore_down(0);
    panic!("nobody raised the semaphore");
}

fn listens() -> ! {
    mutex_lock(1);
    condvar_wait(0, 1);
    panic!("nobody signalled");
}

#[no_mangle]
fn main() -> i32 {
    let left = open("left\0", OpenFlags::CREATE | OpenFlags::RDWR);
    assert!(left > 0);
    assert_eq!(write(left as usize, &[1; 5000]), 5000);
    assert_eq!(unlink("left\0"), 0);
    assert_eq!(mutex_blocking_create(), 0);
    assert_eq!(mutex_blocking_create(), 1);
    assert_eq!(semaphore_create(0), 0);
    assert_eq!(condvar_create(), 0);
    assert_eq!(thread_create(holds as usize, 0), 1);
    assert_eq!(thread_create(listens as usize, 0), 2);
    sleep_blocking(100);
    println!("the main thread woke");
    mutex_lock(0);
    panic!("two threads hold a mutex");
}
