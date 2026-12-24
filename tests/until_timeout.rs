//! `until_timeout PROGRAM MS` runs a program and kills it if it takes longer, after `until_timeout` of rCore-Tutorial-v3. That one gives kill
//! a mask of signals, and this one a number, as the library here does. `scripts/shell.py` starts it.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{exec, exit, fork, get_time, kill, waitpid, yield_, SIGINT};

/// waitpid that does not wait: -2 means that the child still runs.
fn waitpid_nb(pid: usize, code: &mut i32) -> isize {
    let answer: isize;
    // SAFETY: the kernel writes the exit code to `code`.
    unsafe { core::arch::asm!("ecall", inlateout("a0") pid => answer, in("a1") code, in("a7") 260) };
    answer
}

#[no_mangle]
pub fn main(argc: usize, argv: &[&str]) -> i32 {
    assert_eq!(argc, 3, "argc must be 3!");
    let timeout: isize = argv[2].parse().expect("Error when parsing timeout!");
    let pid = fork() as usize;
    if pid == 0 {
        exec(argv[1], &[core::ptr::null()]);
        println!("Error when executing '{}'", argv[1]);
        exit(-4);
    }
    let start = get_time();
    let mut code = 0;
    while get_time() - start <= timeout {
        if waitpid_nb(pid, &mut code) == pid as isize {
            println!("the child exited in time, exit code = {}", code);
            return 0;
        }
        yield_();
    }
    println!("the child has run for {}ms, kill it!", timeout);
    assert_eq!(kill(pid, SIGINT), 0);
    assert_eq!(waitpid(pid, &mut code), pid as isize);
    println!("the exit code of the child is {}", code);
    0
}
