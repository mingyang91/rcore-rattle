//! The platform glue: the only hand-written Rust (TRUST.md T4). It holds the one global pointer
//! to the kernel object, boots the kernel, and turns each trap into calls of `kernel::trap` and
//! `kernel::reap`, or of `kernel::interrupt` alone if a device asks for the kernel, followed by a return to user mode. While no task can
//! run, it waits for interrupts and calls `kernel::interrupt` and `kernel::poll` after each.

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
// The trampoline, which tools/trampoline-asm prints from the tables in kernel/src/trampoline.rt.
global_asm!(include_str!(env!("RCORE_TRAMPOLINE")));

/// The kernel object and the platform: one instance each, reached only from rust_main and
/// trap_handler, which never run at the same time: traps do not nest (TRUST.md A1, A2) and only the
/// boot hart enters the kernel (A9).
static mut KERNEL: Kernel = Kernel::EMPTY;
static mut PLATFORM: Platform = Platform { frames_start: 0 };

/// The word that trap_return's store-conditional names, and nothing else reads or writes. What it holds means nothing.
static mut SCRATCH: u64 = 0;

/// The pattern the unused part of the kernel stack holds, to measure how deep the stack grew.
const STACK_PAINT: u64 = 0x5a5a_5a5a_5a5a_5a5a;

/// Fields of sstatus and sie (RISC-V privileged specification, the sstatus and sie registers).
const SSTATUS_SPIE: u64 = 1 << 5;
const SSTATUS_UXL_64: u64 = 2 << 32;
const SIE_STIE: u64 = 1 << 5;
const SIE_SEIE: u64 = 1 << 9;
/// scause for an external interrupt of S-mode, which the PLIC raises.
const EXTERNAL: u64 = 1 << 63 | 9;

/// The sstatus that tasks run with, built from zero, so no bit comes from the firmware. UXL 2: user
/// mode runs 64-bit. SPIE set, which sret copies into SIE (user mode takes S-mode interrupts either
/// way). Every other writable bit clear: SPP, so sret enters user mode; SIE, so the rest of __restore
/// runs with S-mode interrupts off; UBE, so user mode accesses data little-endian; FS and VS off,
/// since the trap path saves no such registers, so a task that uses them gets an illegal instruction
/// trap; SUM, MXR, SPELP and SDT.
const USER_SSTATUS: u64 = SSTATUS_UXL_64 | SSTATUS_SPIE;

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
    fn __trap_entry();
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
        // A report that cannot be written is lost: to panic here would come back here.
        let _ = sbi::console_write(text.as_ptr() as usize, text.len());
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
extern "C" fn rust_main(hart: usize) -> ! {
    // SAFETY: the BSS after the stack is not yet used by anything; the stack is in use.
    unsafe {
        let start = addr(&sbss);
        core::ptr::write_bytes(start as *mut u8, 0, (addr(&ebss) - start) as usize);
    }
    paint_stack();
    if !sbi::has_all() {
        sbi::shutdown(true);
    }
    // The PLIC's registers that the platform and KernelMap name are those of this hart's S-mode (TRUST.md A34).
    assert!(hart == 0, "the kernel runs on hart 0 alone");
    // The PLIC tells of no source from here on, whatever the firmware left. kernel::boot needs what this call promises of the PLIC, and up to there nothing below
    // reaches a device or calls the HAL.
    kernel::bus::hush(platform());
    // The trampoline's code must fill its page from the start: stvec in user mode is TRAMPOLINE,
    // and trap_return computes __restore's address from __alltraps.
    assert!(code(__alltraps) == addr(&strampoline), "__alltraps is not at the trampoline's start");
    assert!(code(__trampoline_end) - addr(&strampoline) <= PAGE_SIZE, "the trampoline is longer than a page");
    platform().frames_start = addr(&ekernel);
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
        trap_handler: code(__trap_entry),
        user_sstatus: USER_SSTATUS,
    };
    // The premise of kernel::boot, specs.isolation.UserMode, which no proof checks here. It is about the
    // value that boot gets, so nothing may stand between this check and the call.
    let status = machine.user_sstatus;
    assert!(status & !SSTATUS_SPIE == SSTATUS_UXL_64, "user_sstatus is not one for user mode");
    let next = k::boot(kernel(), platform(), machine);
    let satp = k::kernel_satp(kernel());
    // SAFETY: satp is the kernel's address space (kernel_satp's contract), which maps the kernel
    // image and all frames to themselves (KernelMap, TRUST.md A2), so the code keeps running after
    // the switch. sie enables the timer interrupt and the external one, and no other, whatever the firmware left there; they trap
    // only in user mode, since sstatus.SIE stays clear in S-mode, where they only end the wfi in run. The first sfence.vma orders
    // boot's writes to the page tables before the hart reads them. Reading satp back shows
    // that the hart took Sv39: a mode it lacks leaves satp as it was (TRUST.md A10).
    let taken: u64;
    unsafe {
        asm!("sfence.vma", "csrw satp, {}", "sfence.vma", in(reg) satp);
        asm!("csrr {}, satp", out(reg) taken, options(nomem, nostack));
        asm!("csrw sie, {}", in(reg) SIE_STIE | SIE_SEIE);
    }
    assert!(taken == satp, "the hart does not take Sv39 paging");
    run(next)
}

/// Returns to user mode in the task that `next` names, once there is one, or shuts down: when the initial process has exited, or, as a
/// failure, when no thread will ever run again.
fn run(mut next: Next) -> ! {
    loop {
        match next {
            Next::Run(task) => trap_return(k::satp(kernel(), task)),
            Next::Wait => {
                // SAFETY: wfi changes no memory and no register. It returns once the timer interrupt or an external one is pending,
                // which sie enables, although sstatus.SIE is clear, so the hart does not trap. boot, and every timer interrupt
                // and poll since, set the timer.
                unsafe { asm!("wfi", options(nomem, nostack)) };
                // No page is lent: kernel::trap has returned, if one ran (TRUST.md A3). Whatever ended the wfi, the PLIC is asked: it says
                // if there is nothing.
                k::interrupt(kernel(), platform());
                next = k::poll(kernel(), platform());
            }
            Next::Stuck => {
                let _ = writeln!(Console, "[kernel] every thread waits for another; nothing can run");
                sbi::shutdown(true)
            }
            Next::Shutdown => {
                let _ = writeln!(Console, "[kernel] kernel stack used at most {} bytes", stack_used());
                sbi::shutdown(false)
            }
        }
    }
}

/// The trampoline comes here through entry.S's __trap_entry on every trap from user mode, on a fresh
/// kernel stack and in the kernel's address space, with stvec at __kernel_trap already.
#[unsafe(no_mangle)]
extern "C" fn trap_handler() -> ! {
    let scause: u64;
    let stval: u64;
    // SAFETY: reads two CSRs.
    unsafe {
        asm!("csrr {}, scause", out(reg) scause, options(nomem, nostack));
        asm!("csrr {}, stval", out(reg) stval, options(nomem, nostack));
    }
    if scause == EXTERNAL {
        // The thread that runs did not call the kernel, so it goes on. Its registers are in its TrapContext page, which is not lent and to
        // which no reference is made (TRUST.md A3).
        k::interrupt(kernel(), platform());
        run(Next::Run(k::current(kernel())));
    }
    let cause = decode(scause);
    let frame = k::current_trap_frame(kernel());
    // SAFETY: the current task's TrapContext page (current_trap_frame's contract): a page-aligned
    // frame after the kernel image and below MEMORY_END (specs.isolation.Inv), which the kernel's
    // address space maps to itself, writable (KernelMap), that load_task or fork initialized, and no Rust
    // reference points into it. While kernel::trap runs it is the HAL's lent frame (TRUST.md A3),
    // every HAL method that reaches memory by physical address or frame number requires another
    // frame (A4), traps do not nest (A1, A2) and only the boot hart runs (A9). ctx is not used
    // after kernel::trap.
    let ctx = unsafe { &mut *(frame as *mut TrapContext) };
    let next = k::trap(kernel(), platform(), ctx, cause, stval);
    k::reap(kernel(), platform());
    run(next)
}

/// The cause of a trap from user mode that is no external interrupt (RISC-V privileged specification, the scause table).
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
/// registers from its TrapContext page and enters user mode. Before that it gives up the hart's load reservation: a thread
/// that was stopped between its lr and its sc must not find it still valid, since another thread of its process may
/// have written the word meanwhile, and a store of the same hart need not end a reservation (TRUST.md A25).
fn trap_return(satp: u64) -> ! {
    let restore = code(__restore) - code(__alltraps) + TRAMPOLINE;
    // SAFETY: __restore is mapped at the same address in the kernel's and every live task's address
    // space, and the task that run resumes is live (Resumable; specs.isolation.Inv: KernelMap and
    // Home, TRUST.md A2). a0 to a2 are what its theorem asks for (specs.trampoline.Enters).
    // __restore points stvec at the trampoline itself. fence.i makes the loaded user code visible to
    // instruction fetch. An sc ends any reservation of the hart, whether it succeeds or fails; if it succeeds, it writes
    // 0 to SCRATCH, which is aligned, in the BSS, and so mapped writable (KernelMap), and which no reference points to.
    // Neither the jr nor __restore executes an lr. scripts/check-trampoline.py looks for these three instructions.
    unsafe {
        asm!(
            "fence.i",
            "sc.d zero, zero, ({scratch})",
            "jr {restore}",
            scratch = in(reg) &raw mut SCRATCH,
            restore = in(reg) restore as usize,
            in("a0") TRAP_CONTEXT_BASE as usize,
            in("a1") satp as usize,
            in("a2") TRAMPOLINE as usize,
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
