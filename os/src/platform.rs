//! The kernel's HAL on QEMU virt: physical memory through raw pointers, the console and timer
//! through SBI, the `time` CSR, the disk's registers and the memory shared with it, and the applications that link_app.S places in the image.

use core::arch::asm;
use kernel::config::{DISK_REGISTERS, MEMORY_END, PAGE_SIZE};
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

/// The DMA area of kernel/specs/Virtio.antt, in the image's BSS, which rust_main clears. The device writes to it, so no
/// reference covers it, and every access is volatile.
#[repr(C, align(4096))]
struct Area([u64; AREA_SIZE as usize / 8]);
const AREA_SIZE: u64 = 16384;
static mut AREA: Area = Area([0; AREA_SIZE as usize / 8]);
/// The two rings in it.
const AVAILABLE: u64 = 256;
const USED: u64 = 4096;

/// The address of byte `at` of the area.
fn area<T>(at: u64) -> *mut T {
    assert!(at < AREA_SIZE && at % size_of::<T>() as u64 == 0);
    (&raw mut AREA).cast::<u8>().wrapping_add(at as usize).cast()
}

/// The address of the disk's register at offset `at`: the slot is a page of its own, which the kernel's address space maps to
/// itself.
fn register(at: u64) -> *mut u32 {
    assert!(at < PAGE_SIZE && at % 4 == 0);
    core::ptr::with_exposed_provenance_mut((DISK_REGISTERS + at) as usize)
}

/// Orders every access to memory or a device before it before every one after it.
fn fence() {
    // SAFETY: it only orders accesses.
    unsafe { asm!("fence iorw, iorw", options(nostack)) }
}

fn read_register(at: u64) -> u32 {
    fence();
    // SAFETY: a register of the disk.
    let value = unsafe { register(at).read_volatile() };
    fence();
    value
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

    fn dma_base(&self) -> u64 {
        // The image is mapped to itself, so the address is the physical one.
        area::<u8>(0).expose_provenance() as u64
    }

    fn disk_register(&mut self, at: u64) -> u32 {
        read_register(at)
    }

    fn set_disk_register(&mut self, at: u64, value: u32) {
        fence();
        // SAFETY: a register of the disk. A device may use a queue as soon as it knows where it is, and this method's contract
        // allows only the steps of specs.virtio.starting, in their order, so no queue lies anywhere but in the area.
        unsafe { register(at).write_volatile(value) };
        fence();
    }

    fn disk_capacity(&mut self) -> u64 {
        // The legacy interface has nothing that says whether the two halves belong together, so read until they repeat.
        let mut last = None;
        loop {
            let capacity = read_register(0x100) as u64 + ((read_register(0x104) as u64) << 32);
            if last == Some(capacity) {
                return capacity;
            }
            last = Some(capacity);
        }
    }

    fn dma_read(&mut self, at: u64) -> u64 {
        // SAFETY: a word of the area.
        let value = unsafe { area::<u64>(at).read_volatile() };
        // The hart must not read later than it writes the index of the available ring: the device may have changed the word then.
        fence();
        value
    }

    fn dma_write(&mut self, at: u64, value: u64) {
        // SAFETY: a word of the area.
        unsafe { area::<u64>(at).write_volatile(value) }
    }

    fn fence(&mut self) {
        fence();
    }

    fn offer(&mut self, turn: u64, head: u64) {
        // SAFETY: an entry of the available ring, after its flags and its index.
        unsafe { area::<u16>(AVAILABLE + 4 + 2 * (turn % 16)).write_volatile(head as u16) }
    }

    fn publish(&mut self, turn: u64) {
        // SAFETY: the index of the available ring.
        unsafe { area::<u16>(AVAILABLE + 2).write_volatile(turn as u16) }
    }

    fn notify(&mut self) {
        // SAFETY: the register QueueNotify; 0 is the one queue.
        unsafe { register(0x50).write_volatile(0) }
    }

    fn used(&mut self) -> u16 {
        // SAFETY: the index of the used ring.
        unsafe { area::<u16>(USED + 2).read_volatile() }
    }

    fn used_elem(&mut self, turn: u64) -> u32 {
        // SAFETY: the id in an entry of the used ring, after its flags and its index.
        unsafe { area::<u32>(USED + 4 + 8 * (turn % 16)).read_volatile() }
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
