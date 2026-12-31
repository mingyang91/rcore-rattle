//! The kernel's HAL on QEMU virt: physical memory through raw pointers, the console and timer
//! through SBI, the `time` CSR, the registers of the disk, the keyboard, the mouse, the display and the network device, the memory shared with them, the PLIC, and the UART's interrupt.

use core::arch::asm;
use kernel::config::{DISK_REGISTERS, MEMORY_END, NET_REGISTERS, PAGE_SIZE, PLIC_CLAIM, QUEUE_REGISTERS};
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

/// The memory that each device shares with the kernel, in the image's BSS, which rust_main clears: the network device's (kernel/specs/Wire.antt), a page for each of the
/// keyboard, the mouse and the display (Queue.antt), and the disk's (Virtio.antt). The devices write to it, so no reference covers it, and every access is volatile.
#[repr(C, align(4096))]
struct Shared<const WORDS: usize>([u64; WORDS]);
static mut WIRE: Shared<5120> = Shared([0; 5120]);
static mut PAGES: [Shared<512>; 3] = [const { Shared([0; 512]) }; 3];
static mut AREA: Shared<2048> = Shared([0; 2048]);

/// The address of byte `at` of the memory of slot `k` (`place` and `extent`, kernel/specs/Bus.antt).
fn shared<T>(k: u64, at: u64) -> *mut T {
    let (start, size) = match k {
        0 => ((&raw mut WIRE).cast::<u8>(), size_of::<Shared<5120>>()),
        1..=3 => ((&raw mut PAGES).cast::<u8>().wrapping_add((PAGE_SIZE * (k - 1)) as usize), PAGE_SIZE as usize),
        4 => ((&raw mut AREA).cast::<u8>(), size_of::<Shared<2048>>()),
        _ => panic!("no device has slot {k}"),
    };
    assert!(at < size as u64 && at % size_of::<T>() as u64 == 0, "a device does not share this memory");
    start.wrapping_add(at as usize).cast()
}

/// The address of the word at offset `at` of it, which lies in no ring.
fn word(k: u64, at: u64) -> *mut u64 {
    assert!(
        match k {
            0 => at % PAGE_SIZE < 256 || at >= 6144,
            4 => !(256..512).contains(&at) && !(4096..4352).contains(&at),
            _ => at < 1024 || at >= 2560,
        },
        "a word of a ring"
    );
    shared(k, at)
}

/// The address of the register at offset `at` of slot `k`, or of what its configuration has there: the slot is a page of its own, which the kernel's address space maps to
/// itself, and the five slots follow one another.
fn slot<T>(k: u64, at: u64) -> *mut T {
    assert!(k < 5 && at < PAGE_SIZE && at % size_of::<T>() as u64 == 0, "access outside a device's registers");
    core::ptr::with_exposed_provenance_mut((NET_REGISTERS + PAGE_SIZE * k + at) as usize)
}
// The kernel maps the pages by these three constants (`kernel_space`, kernel/src/space.rt).
const _: () = assert!(QUEUE_REGISTERS == NET_REGISTERS + PAGE_SIZE && DISK_REGISTERS == NET_REGISTERS + 4 * PAGE_SIZE);

/// The address of the PLIC's register at `at`. Only the page PLIC_CLAIM is mapped once paging is on; the others are used before.
fn plic(at: u64) -> *mut u32 {
    assert!(at >= PLIC && at < PLIC_CLAIM + PAGE_SIZE && at % 4 == 0, "access outside the PLIC");
    core::ptr::with_exposed_provenance_mut(at as usize)
}
const PLIC: u64 = 0x0c00_0000;
/// Where the S-mode of hart 0 claims and completes interrupts (PLIC specification, "Memory Map"; TRUST.md A34).
const CLAIM: u64 = PLIC_CLAIM + 4;
/// The UART's interrupt enable register (16550).
const UART_INTERRUPTS: usize = 0x1000_0001;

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

    fn take(&mut self, pa: u64) -> TrapContext {
        self.check(pa, PAGE_SIZE, PAGE_SIZE);
        // SAFETY: check() keeps the page inside the frames, and aligned. The allocator has zeroed it, load_task, exec or fork has written the TrapContext
        // in it, and the trampoline has written it since. It is words alone, so any values make one, and it has no Drop, so it may be copied. No reference
        // covers the page: one from trap_context would borrow the platform.
        unsafe { (pa as *const TrapContext).read() }
    }

    fn give(&mut self, pa: u64, ctx: &TrapContext) {
        self.check(pa, PAGE_SIZE, PAGE_SIZE);
        // SAFETY: check() and the page are as in take. ctx is not in the page: it is a local of entry::handle on the kernel stack, which is in the image's
        // BSS, and check() keeps the page behind the image. Nor could it come from trap_context, whose reference borrows the platform.
        unsafe { (pa as *mut TrapContext).copy_from_nonoverlapping(ctx, 1) }
    }

    fn wait(&mut self) {
        // SAFETY: wfi changes no memory and no register. It returns once the timer interrupt or an external one is pending,
        // which sie enables, although sstatus.SIE is clear, so the hart does not trap. boot, and every timer interrupt
        // and poll since, set the timer.
        unsafe { asm!("wfi", options(nomem, nostack)) };
    }

    // From here to `set_uart_interrupts` most methods are one volatile access of the width that their type has, and no more. What may be accessed when, and every
    // fence between two of them, is in the contracts of these methods and in kernel/src/bus.rt. The exceptions are `shared_base` and `disk_begin`, which make no
    // access, and `fence`. `claim` and `complete`, after them, are one access each with a fence of their own before and after it.

    fn shared_base(&self, k: u64) -> u64 {
        // The image is mapped to itself, so the address is the physical one.
        shared::<u8>(k, 0).expose_provenance() as u64
    }

    fn fence(&mut self) {
        // SAFETY: it only orders accesses.
        unsafe { asm!("fence iorw, iorw", options(nostack)) }
    }

    fn shared_read(&mut self, k: u64, at: u64) -> u64 {
        // SAFETY: a word of the memory that slot k shares, by `word`; so are the next four, by `shared`.
        unsafe { word(k, at).read_volatile() }
    }

    fn shared_write(&mut self, k: u64, at: u64, value: u64) {
        // SAFETY: as in shared_read.
        unsafe { word(k, at).write_volatile(value) }
    }

    fn ring_write16(&mut self, k: u64, at: u64, value: u16) {
        // SAFETY: as in shared_read.
        unsafe { shared::<u16>(k, at).write_volatile(value) }
    }

    fn ring_read16(&mut self, k: u64, at: u64) -> u16 {
        // SAFETY: as in shared_read.
        unsafe { shared::<u16>(k, at).read_volatile() }
    }

    fn ring_read32(&mut self, k: u64, at: u64) -> u32 {
        // SAFETY: as in shared_read.
        unsafe { shared::<u32>(k, at).read_volatile() }
    }

    fn register(&mut self, k: u64, at: u64) -> u32 {
        // SAFETY: a register of slot k, by `slot`.
        unsafe { slot::<u32>(k, at).read_volatile() }
    }

    fn set_register(&mut self, k: u64, at: u64, value: u32) {
        // SAFETY: a register of slot k. A device may use a queue as soon as it knows where it is, and this method's contract allows only the steps that start a device,
        // in their order (`Starts`, kernel/specs/Bus.antt), so no queue lies anywhere but in the memory that the slot shares.
        unsafe { slot::<u32>(k, at).write_volatile(value) }
    }

    fn config_byte(&mut self, k: u64, at: u64) -> u8 {
        // SAFETY: a byte of the configuration of slot k, which lies behind its registers.
        unsafe { slot::<u8>(k, at).read_volatile() }
    }

    fn disk_size(&mut self, at: u64) -> u32 {
        assert!(at == 0x100 || at == 0x104, "not a half of the disk's capacity");
        // SAFETY: a half of a field of the disk's configuration, which lies behind its registers.
        unsafe { slot::<u32>(4, at).read_volatile() }
    }

    fn disk_begin(&mut self) {}

    fn plic(&mut self, at: u64) -> u32 {
        // SAFETY: a register of the PLIC, by `plic`. No reference covers it.
        unsafe { plic(at).read_volatile() }
    }

    fn set_plic(&mut self, at: u64, value: u32) {
        // SAFETY: as in plic. What it changes is which interrupts come, and those come in user mode or end a wfi (TRUST.md A1).
        unsafe { plic(at).write_volatile(value) }
    }

    fn set_uart_interrupts(&mut self, value: u8) {
        // SAFETY: a register of the UART, which OpenSBI has set up and does not write again (TRUST.md A35).
        unsafe { core::ptr::with_exposed_provenance_mut::<u8>(UART_INTERRUPTS).write_volatile(value) }
    }

    fn claim(&mut self) -> u32 {
        self.fence();
        let source = self.plic(CLAIM);
        self.fence();
        source
    }

    fn complete(&mut self, source: u32) {
        self.fence();
        self.set_plic(CLAIM, source);
        self.fence();
    }
}
