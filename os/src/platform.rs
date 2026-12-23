//! The kernel's HAL on QEMU virt: physical memory through raw pointers, the console and timer
//! through SBI, the `time` CSR, and the applications that link_app.S places in the image.

use core::arch::asm;
use kernel::config::{MEMORY_END, PAGE_SIZE};
use kernel::hal::Hal;
use kernel::trap::TrapContext;

pub struct Platform {
    /// The first byte the kernel may read or write through the HAL: the end of the kernel image.
    pub frames_start: u64,
}

impl Platform {
    /// Checks that [pa, pa + len) lies in the frames after the kernel image, the only memory the
    /// kernel reaches through the HAL. Paging maps that memory to itself, so `pa` is also the
    /// address to dereference, with paging on or off.
    fn check(&self, pa: u64, len: u64, align: u64) {
        assert!(
            pa >= self.frames_start && pa <= MEMORY_END && MEMORY_END - pa >= len && pa % align == 0,
            "HAL access outside the frames"
        );
    }
}

unsafe extern "C" {
    safe static _num_app: u64;
}

impl Hal for Platform {
    fn console_write(&mut self, bytes: &[u8]) {
        // Kernel memory is mapped to itself, so the slice's address is its physical address.
        assert!(crate::sbi::console_write(bytes.as_ptr() as usize, bytes.len()), "SBI cannot write to the console");
    }

    fn console_write_phys(&mut self, pa: u64, len: u64) {
        self.check(pa, len, 1);
        assert!(crate::sbi::console_write(pa as usize, len as usize), "SBI cannot write to the console");
    }

    fn console_read(&mut self) -> Option<u8> {
        crate::sbi::console_read()
    }

    fn time(&mut self) -> u64 {
        let time: u64;
        // SAFETY: reads the time CSR, which has no side effect.
        unsafe { asm!("csrr {}, time", out(reg) time, options(nomem, nostack)) };
        time
    }

    fn set_timer(&mut self, deadline: u64) {
        crate::sbi::set_timer(deadline);
    }

    fn read_u64(&mut self, pa: u64) -> u64 {
        self.check(pa, 8, 8);
        // SAFETY: check() keeps pa inside the frames; the kernel's contract keeps it off the lent
        // frame, the only one a Rust reference covers (TRUST.md A4).
        unsafe { (pa as *const u64).read_volatile() }
    }

    fn write_u64(&mut self, pa: u64, value: u64) {
        self.check(pa, 8, 8);
        // SAFETY: as in read_u64.
        unsafe { (pa as *mut u64).write_volatile(value) }
    }

    fn read_u8(&mut self, pa: u64) -> u8 {
        self.check(pa, 1, 1);
        // SAFETY: as in read_u64.
        unsafe { (pa as *const u8).read_volatile() }
    }

    fn write_u8(&mut self, pa: u64, value: u8) {
        self.check(pa, 1, 1);
        // SAFETY: as in read_u64.
        unsafe { (pa as *mut u8).write_volatile(value) }
    }

    fn zero_page(&mut self, ppn: u64) {
        let pa = ppn * PAGE_SIZE;
        self.check(pa, PAGE_SIZE, PAGE_SIZE);
        // SAFETY: as in read_u64.
        unsafe { core::ptr::write_bytes(pa as *mut u8, 0, PAGE_SIZE as usize) }
    }

    fn trap_context(&mut self, pa: u64) -> &mut TrapContext {
        self.check(pa, PAGE_SIZE, PAGE_SIZE);
        // SAFETY: check() keeps the page inside the frames; the kernel's contract keeps it off the
        // lent frame (TRUST.md A4); the reference borrows the platform, so no other HAL access
        // reaches the page while it lives.
        unsafe { &mut *(pa as *mut TrapContext) }
    }

    fn app_count(&self) -> usize {
        // SAFETY: reads the first u64 of the table.
        unsafe { table().read() as usize }
    }

    fn app(&self, index: usize) -> &'static [u8] {
        assert!(index < self.app_count());
        // SAFETY: link_app.S places after _num_app the start and the end of each blob, as 2 * _num_app
        // u64 values, and the blobs themselves in .data, which nothing writes. Each application is
        // two blobs, its name and its ELF image.
        unsafe {
            let start = table().add(1 + 2 * index).read();
            let end = table().add(2 + 2 * index).read();
            core::slice::from_raw_parts(start as *const u8, (end - start) as usize)
        }
    }
}

/// The table that link_app.S writes at _num_app. It is longer than the one u64 that the extern
/// declaration names, so the pointer is made from the address, not from the declaration.
fn table() -> *const u64 {
    let address = (&raw const _num_app).expose_provenance();
    core::ptr::with_exposed_provenance::<u64>(address)
}
