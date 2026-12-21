//! The platform glue: the only hand-written Rust (TRUST.md T4). It holds the one global pointer
//! to the kernel object, boots the kernel, and turns each trap into calls of `kernel::trap` and
//! `kernel::reap` followed by a return to user mode.

#![no_std]
#![no_main]

mod platform;
mod sbi;

use core::arch::{asm, global_asm};
use core::fmt::{self, Write};
use kernel::config::{PAGE_SIZE, TRAMPOLINE, TRAP_CONTEXT_BASE};
use kernel::hal::Machine;
use kernel::kernel::{self as k, Kernel};
use kernel::sched::Next;
use kernel::trap::{Cause, TrapContext};
use platform::Platform;

global_asm!(include_str!("entry.S"));
global_asm!(include_str!("trap.S"));
global_asm!(include_str!(env!("RCORE_LINK_APP")));

/// The kernel object and the platform: one instance each, reached only from rust_main and
/// trap_handler, which never run at the same time: traps do not nest (TRUST.md A1, A2) and only the
/// boot hart enters the kernel (A9).
static mut KERNEL: Kernel = Kernel::EMPTY;
static mut PLATFORM: Platform = Platform { frames_start: 0 };

/// The pattern the unused part of the kernel stack holds, to measure how deep the stack grew.
const STACK_PAINT: u64 = 0x5a5a_5a5a_5a5a_5a5a;

/// Bits of sstatus (RISC-V privileged specification, the sstatus register).
const SSTATUS_SIE: u64 = 1 << 1;
const SSTATUS_SPIE: u64 = 1 << 5;
const SSTATUS_UBE: u64 = 1 << 6;
const SSTATUS_SPP: u64 = 1 << 8;
const SSTATUS_VS: u64 = 3 << 9;
const SSTATUS_FS: u64 = 3 << 13;

unsafe extern "C" {
    safe static stext: u8;
    safe static etext: u8;
    safe static srodata: u8;
    safe static erodata: u8;
    safe static sdata: u8;
    safe static edata: u8;
    safe static sbss_with_stack: u8;
    safe static sbss: u8;
    safe static ebss: u8;
    safe static ekernel: u8;
    safe static strampoline: u8;
    safe static boot_stack_lower_bound: u8;
    safe static boot_stack_top: u8;
    fn __alltraps();
    fn __restore();
    fn __trampoline_end();
    fn __kernel_trap();
}

fn addr(symbol: &u8) -> u64 {
    symbol as *const u8 as u64
}

fn code(function: unsafe extern "C" fn()) -> u64 {
    function as *const () as u64
}

fn kernel() -> &'static mut Kernel {
    // SAFETY: see KERNEL; at most one of these references is live at a time.
    unsafe { &mut *(&raw mut KERNEL) }
}

fn platform() -> &'static mut Platform {
    // SAFETY: see KERNEL.
    unsafe { &mut *(&raw mut PLATFORM) }
}

/// The console, written through SBI DBCN directly, so that the panic path needs no `Platform`.
struct Console;

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // Kernel memory is mapped to itself, so the address of the text is its physical address.
        sbi::console_write(text.as_ptr() as usize, text.len());
        Ok(())
    }
}

/// Fills the kernel stack below the current frame with STACK_PAINT.
fn paint_stack() {
    let sp: u64;
    // SAFETY: reads the stack pointer.
    unsafe { asm!("mv {}, sp", out(reg) sp, options(nomem, nostack)) };
    let mut at = addr(&boot_stack_lower_bound);
    while at + 8 < sp - 64 {
        // SAFETY: [lower bound, sp - 64) is stack that no frame uses yet.
        unsafe { (at as *mut u64).write_volatile(STACK_PAINT) };
        at += 8;
    }
}

/// How many bytes of the kernel stack have been used at most.
fn stack_used() -> u64 {
    let mut at = addr(&boot_stack_lower_bound);
    // SAFETY: reads the kernel stack's own memory.
    while at < addr(&boot_stack_top) && unsafe { (at as *const u64).read_volatile() } == STACK_PAINT {
        at += 8;
    }
    addr(&boot_stack_top) - at
}

/// entry.S has turned S-mode interrupts and the floating-point and vector units off and pointed
/// stvec at __kernel_trap, so a trap during boot stops the kernel with a report.
#[unsafe(no_mangle)]
extern "C" fn rust_main() -> ! {
    // SAFETY: the BSS after the stack is not yet used by anything; the stack is in use.
    unsafe {
        let start = addr(&sbss);
        core::ptr::write_bytes(start as *mut u8, 0, (addr(&ebss) - start) as usize);
    }
    paint_stack();
    if !sbi::has_all() {
        sbi::shutdown(true);
    }
    // The trampoline's code must fill its page from the start: stvec in user mode is TRAMPOLINE,
    // and trap_return computes __restore's address from __alltraps.
    assert!(code(__alltraps) == addr(&strampoline), "__alltraps is not at the trampoline's start");
    assert!(code(__trampoline_end) - addr(&strampoline) <= PAGE_SIZE, "the trampoline is longer than a page");
    platform().frames_start = addr(&ekernel);
    let sstatus: u64;
    // SAFETY: reads sstatus.
    unsafe { asm!("csrr {}, sstatus", out(reg) sstatus, options(nomem, nostack)) };
    let machine = Machine {
        stext: addr(&stext),
        etext: addr(&etext),
        srodata: addr(&srodata),
        erodata: addr(&erodata),
        sdata: addr(&sdata),
        edata: addr(&edata),
        sbss_with_stack: addr(&sbss_with_stack),
        ebss: addr(&ebss),
        ekernel: addr(&ekernel),
        strampoline: addr(&strampoline),
        kernel_stack_top: addr(&boot_stack_top),
        trap_handler: trap_handler as *const () as u64,
        // SPP clear, so sret enters user mode; SIE clear, so the rest of __restore runs with S-mode
        // interrupts off; SPIE set, which sret copies into SIE (user mode takes S-mode interrupts
        // either way); UBE clear, so user mode accesses data little-endian; FS and VS off, since
        // the trap path saves no such registers: a task that uses them gets an illegal instruction
        // trap. The other bits keep the firmware's values.
        user_sstatus: (sstatus & !(SSTATUS_SPP | SSTATUS_SIE | SSTATUS_UBE | SSTATUS_FS | SSTATUS_VS)) | SSTATUS_SPIE,
    };
    let next = k::boot(kernel(), platform(), machine);
    let satp = k::kernel_satp(kernel());
    // SAFETY: satp is the kernel's address space (kernel_satp's contract), which maps the kernel
    // image and all frames to themselves (KernelMap, TRUST.md A2), so the code keeps running after
    // the switch; the timer interrupt is enabled only for user mode,
    // since sstatus.SIE stays clear in S-mode.
    unsafe {
        asm!("csrw satp, {}", "sfence.vma", in(reg) satp);
        asm!("csrs sie, {}", in(reg) 1usize << 5);
    }
    run(next)
}

/// Returns to user mode in the task that `next` names, or shuts down.
fn run(next: Next) -> ! {
    match next {
        Next::Run(task) => trap_return(k::satp(kernel(), task)),
        Next::Shutdown => {
            let _ = writeln!(Console, "[kernel] kernel stack used at most {} bytes", stack_used());
            sbi::shutdown(false)
        }
    }
}

/// The trampoline jumps here on every trap from user mode, on a fresh kernel stack and in the
/// kernel's address space. Until the first instruction below sets stvec, the function's prologue
/// runs with stvec still at the trampoline; it only stores to the kernel stack, which the
/// kernel's address space maps, so it raises no exception.
#[unsafe(no_mangle)]
extern "C" fn trap_handler() -> ! {
    let scause: u64;
    let stval: u64;
    // SAFETY: points traps from kernel mode at __kernel_trap and reads two CSRs.
    unsafe {
        asm!("csrw stvec, {}", in(reg) __kernel_trap as *const () as usize);
        asm!("csrr {}, scause", out(reg) scause, options(nomem, nostack));
        asm!("csrr {}, stval", out(reg) stval, options(nomem, nostack));
    }
    let cause = decode(scause);
    let frame = k::current_trap_frame(kernel());
    // SAFETY: the current task's TrapContext page: a page-aligned frame after the kernel image
    // (specs.isolation.Inv) that load_task initialized, and no Rust reference points into it. While
    // kernel::trap runs it is the HAL's lent frame (TRUST.md A3), every HAL method that takes a
    // physical address requires another frame (A4), traps do not nest (A1, A2) and only the boot hart
    // runs (A9). ctx is not used after kernel::trap.
    let ctx = unsafe { &mut *(frame as *mut TrapContext) };
    let next = k::trap(kernel(), platform(), ctx, cause, stval);
    k::reap(kernel(), platform());
    run(next)
}

/// The cause of a trap from user mode (RISC-V privileged specification, the scause table).
fn decode(scause: u64) -> Cause {
    let interrupt = scause >> 63 == 1;
    match (interrupt, scause & !(1 << 63)) {
        (true, 5) => Cause::Timer,
        (false, 8) => Cause::UserEcall,
        (false, 2) => Cause::IllegalInstruction,
        (false, 1 | 5 | 7 | 12 | 13 | 15) => Cause::PageFault,
        _ => Cause::Other,
    }
}

/// Switches to the task's address space at the trampoline's __restore, which restores the task's
/// registers from its TrapContext page and enters user mode.
fn trap_return(satp: u64) -> ! {
    let restore = code(__restore) - code(__alltraps) + TRAMPOLINE;
    // SAFETY: one block, so that no code runs between pointing stvec at the trampoline and leaving
    // for it; __restore is mapped at the same address in the kernel's and every task's address
    // space (specs.isolation.Inv: KernelMap and Home, TRUST.md A2); fence.i makes the
    // loaded user code visible to instruction fetch.
    unsafe {
        asm!(
            "csrw stvec, {trampoline}",
            "fence.i",
            "jr {restore}",
            trampoline = in(reg) TRAMPOLINE as usize,
            restore = in(reg) restore as usize,
            in("a0") TRAP_CONTEXT_BASE as usize,
            in("a1") satp as usize,
            options(noreturn)
        );
    }
}

/// Traps in kernel mode are not expected: the kernel runs with interrupts off and raises no
/// exception (TRUST.md A1, A2). If one happens, entry.S's __kernel_trap comes here and the kernel
/// stops.
#[unsafe(no_mangle)]
extern "C" fn trap_from_kernel() -> ! {
    let (scause, sepc, stval): (u64, u64, u64);
    // SAFETY: reads three CSRs.
    unsafe {
        asm!("csrr {}, scause", out(reg) scause, options(nomem, nostack));
        asm!("csrr {}, sepc", out(reg) sepc, options(nomem, nostack));
        asm!("csrr {}, stval", out(reg) stval, options(nomem, nostack));
    }
    let _ = writeln!(Console, "[kernel] trap from kernel mode: scause = {scause:#x}, sepc = {sepc:#x}, stval = {stval:#x}");
    sbi::shutdown(true)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = writeln!(Console, "[kernel] {info}");
    sbi::shutdown(true)
}
