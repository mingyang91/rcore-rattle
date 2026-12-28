//! listen, accept, read, write and close as a small server uses them: it takes one connection to port 80, reads the request to its end, answers it and closes the connection,
//! so that the other side reads the answer to its end. `scripts/net.py` starts this as the initial process and is the client, on QEMU's own network. A check that fails panics.

#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{accept, close, listen, read, write};

#[no_mangle]
pub fn main() -> i32 {
    let door = listen(80);
    assert_eq!(door, 3);
    println!("listening");
    let fd = accept(door as usize);
    assert_eq!(fd, 4);
    static mut REQUEST: [u8; 10000] = [0; 10000];
    // SAFETY: nobody else uses it.
    let request = unsafe { &mut *core::ptr::addr_of_mut!(REQUEST) };
    let mut len = 0;
    // The client sends no more after its request.
    loop {
        let n = read(fd as usize, &mut request[len..]);
        assert!(n >= 0);
        if n == 0 {
            break;
        }
        len += n as usize;
    }
    // The answer is the request backwards, in one write.
    request[..len].reverse();
    assert_eq!(write(fd as usize, &request[..len]), len as isize);
    assert_eq!(close(fd as usize), 0);
    assert_eq!(close(door as usize), 0);
    println!("served {} bytes", len);
    0
}
