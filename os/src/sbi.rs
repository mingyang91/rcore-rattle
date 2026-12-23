//! SBI calls (SBI specification 2.0): BASE to probe, DBCN to write to and read from the console, TIME to arm the
//! timer, SRST to shut down. No legacy extension is used.

use core::arch::asm;

const EID_BASE: usize = 0x10;
const EID_TIME: usize = 0x5449_4d45;
const EID_SRST: usize = 0x5352_5354;
const EID_DBCN: usize = 0x4442_434e;

/// An SBI call: a7 is the extension, a6 the function, a0..a2 the arguments. Returns (error, value).
fn call(eid: usize, fid: usize, a0: usize, a1: usize, a2: usize) -> (isize, usize) {
    let error: isize;
    let value: usize;
    // SAFETY: an ecall to the SBI firmware; it clobbers only a0 and a1 (SBI specification 3.1).
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") a0 => error,
            inlateout("a1") a1 => value,
            in("a2") a2,
            in("a6") fid,
            in("a7") eid,
        );
    }
    (error, value)
}

/// Whether the firmware has extension `eid` (BASE function 3, probe_extension).
pub fn has(eid: usize) -> bool {
    call(EID_BASE, 3, eid, 0, 0).1 != 0
}

pub fn has_all() -> bool {
    has(EID_TIME) && has(EID_SRST) && has(EID_DBCN)
}

/// Writes `len` bytes of physical memory at `pa` to the console, and returns whether it could. DBCN may
/// write fewer bytes than asked, so this calls it until all are written or the firmware reports an error. A
/// firmware that kept reporting success with no byte written would keep this loop going; OpenSBI
/// writes to its UART before it returns, so it always makes progress.
pub fn console_write(pa: usize, len: usize) -> bool {
    let mut done = 0;
    while done < len {
        let (error, written) = call(EID_DBCN, 0, len - done, pa + done, 0);
        if error != 0 {
            return false;
        }
        done += written;
    }
    true
}

/// The next byte that the console has read, or None if there is none yet (DBCN function 1, console_read, which
/// does not wait). Panics if the firmware reports an error.
pub fn console_read() -> Option<u8> {
    let mut byte = 0u8;
    // Kernel memory is mapped to itself, so the address of `byte` is its physical address.
    let at = (&raw mut byte).expose_provenance();
    let (error, read) = call(EID_DBCN, 1, 1, at, 0);
    assert!(error == 0 && read <= 1, "SBI cannot read from the console");
    // The asm! block may write memory, so `byte` is read again after it.
    if read == 1 { Some(byte) } else { None }
}

/// Asks for a timer interrupt when `time` reaches `deadline` (TIME function 0, set_timer).
pub fn set_timer(deadline: u64) {
    call(EID_TIME, 0, deadline as usize, 0, 0);
}

/// Shuts the machine down (SRST function 0: type 0 shutdown, reason 0 none or 1 system failure).
pub fn shutdown(failure: bool) -> ! {
    call(EID_SRST, 0, 0, failure as usize, 0);
    loop {
        // SAFETY: waits for an interrupt; with S-mode interrupts off, it may also return at once.
        unsafe { asm!("wfi", options(nomem, nostack)) };
    }
}
