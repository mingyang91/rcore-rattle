//! Never ends by itself, as `infloop` of rCore-Tutorial-v3. `tests/until_timeout.rs` runs it.
#![no_std]
#![no_main]

extern crate user_lib;

#[no_mangle]
fn main() -> i32 {
    loop {}
}
