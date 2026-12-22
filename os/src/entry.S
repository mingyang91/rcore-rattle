# The kernel's first instructions. OpenSBI enters here in S-mode at 0x80200000, with paging off.
# Before any Rust code runs, it sets what the kernel relies on instead of what the firmware left:
# S-mode interrupts off (sstatus.SIE), the floating-point and vector units off (sstatus.FS and VS,
# so any such instruction traps), and stvec at __kernel_trap. Then it sets the stack pointer to the
# top of the one kernel stack and calls the glue's rust_main.
    .section .text.entry
    .globl _start
_start:
    csrci sstatus, 1 << 1
    li t0, (3 << 13) | (3 << 9)
    csrc sstatus, t0
    la t0, __kernel_trap
    csrw stvec, t0
    la sp, boot_stack_top
    call rust_main

# The kernel stack: rust_main runs on it at boot, and every trap starts at its top again.
    .section .bss.stack
    .balign 4096
    .globl boot_stack_lower_bound
boot_stack_lower_bound:
    .space 4096 * 16
    .globl boot_stack_top
boot_stack_top:

# Where traps enter the kernel's own code. The trampoline jumps to __trap_entry after a trap from user
# mode, having set stvec to the address four bytes on, which must be __kernel_trap: the entry for
# traps from kernel mode (kernel/src/trampoline.rt). stvec needs a multiple of four, and the C
# extension would shorten the jumps, so it is off here. linker.ld checks both addresses.
    .section .text
    .option push
    .option norvc
    .balign 4
    .globl __trap_entry
__trap_entry:
    j trap_handler
    .globl __kernel_trap
__kernel_trap:
    j trap_from_kernel
    .option pop
