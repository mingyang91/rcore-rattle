//! Writes what it reads from standard input to standard output, until the end, with capital letters for small ones.
//! `scripts/shell.py` puts it into pipelines.

#![no_std]
#![no_main]

extern crate user_lib;

use user_lib::{read, write};

#[no_mangle]
pub fn main() -> i32 {
    let mut buffer = [0; 100];
    loop {
        let n = read(0, &mut buffer);
        if n <= 0 {
            return n as i32;
        }
        let bytes = &mut buffer[..n as usize];
        bytes.make_ascii_uppercase();
        assert_eq!(write(1, bytes), n);
    }
}
