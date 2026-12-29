//! What a loss of power leaves of a write that starts far behind the end of its file. The kernel first makes the file as long as the place where the write
//! starts, 8 KiB of zeros in each transaction, and then the bytes go in. `scripts/run-qemu.sh` boots this twice on one disk. The first run is ended by
//! `scripts/cut.py` while the file grows. The second finds a file of zeros that is shorter than that place, and none of the bytes.
#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{close, open, read, write, OpenFlags};

const FAR: usize = 100_000;

#[no_mangle]
fn main() -> i32 {
    let mut bytes = [0u8; 1000];
    let left = open("grown\0", OpenFlags::RDONLY);
    if left >= 0 {
        let mut size = 0;
        loop {
            let n = read(left as usize, &mut bytes);
            assert!(n >= 0);
            if n == 0 {
                break;
            }
            assert!(bytes[..n as usize].iter().all(|b| *b == 0));
            size += n as usize;
        }
        assert!(size > 0 && size < FAR && size % 8192 == 0);
        println!("the file has {} zeros and nothing else", size);
        return 0;
    }
    let far = open("grown\0", OpenFlags::CREATE | OpenFlags::WRONLY);
    assert_eq!(far, 3);
    for _ in 0..FAR / bytes.len() {
        assert_eq!(write(3, &[b'x'; 1000]), 1000);
    }
    let emptied = open("grown\0", OpenFlags::TRUNC | OpenFlags::WRONLY);
    assert_eq!(emptied, 4);
    assert_eq!(close(4), 0);
    println!("the file is empty, and the next write starts at {}", FAR);
    assert_eq!(write(3, b"the bytes"), 9);
    println!("the write returned");
    0
}
