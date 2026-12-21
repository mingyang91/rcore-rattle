# The kernel's first instructions. OpenSBI enters here in S-mode at 0x80200000, with paging off.
# It sets the stack pointer to the top of the one kernel stack and calls the glue's rust_main.
    .section .text.entry
    .globl _start
_start:
    la sp, boot_stack_top
    call rust_main

# The kernel stack: rust_main runs on it at boot, and every trap starts at its top again.
    .section .bss.stack
    .globl boot_stack_lower_bound
boot_stack_lower_bound:
    .space 4096 * 16
    .globl boot_stack_top
boot_stack_top:

# stvec while the kernel runs. stvec needs a 4-byte-aligned address, so the entry is here and not a
# Rust function, which the C extension may align to 2 bytes only.
    .section .text
    .globl __kernel_trap
    .align 2
__kernel_trap:
    j trap_from_kernel
