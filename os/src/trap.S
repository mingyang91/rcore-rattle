# The trampoline: mapped at the same virtual address (TRAMPOLINE) in the kernel's and in every
# task's address space, so it keeps running when it switches satp.
# The TrapContext page lies at TRAP_CONTEXT_BASE in each task's space, laid out as
# kernel/src/trap.rt says: x0..x31 at 0, then sstatus, sepc, kernel_satp, kernel_sp, trap_handler.
.altmacro
.macro SAVE_GP n
    sd x\n, \n*8(sp)
.endm
    .section .text.trampoline
    .globl __alltraps
    .align 2
# stvec points here while a task runs. sscratch holds TRAP_CONTEXT_BASE.
__alltraps:
    csrrw sp, sscratch, sp
    # now sp is the TrapContext page, and sscratch the user stack pointer
    sd x1, 1*8(sp)
    # x2 (sp) is saved below; x0 needs no saving
    sd x3, 3*8(sp)
    sd x4, 4*8(sp)
    .set n, 5
    .rept 27
        SAVE_GP %n
        .set n, n+1
    .endr
    # t0..t2 are saved, so they are free now
    csrr t0, sstatus
    csrr t1, sepc
    sd t0, 32*8(sp)
    sd t1, 33*8(sp)
    csrr t2, sscratch
    sd t2, 2*8(sp)
    ld t0, 34*8(sp)
    ld t1, 36*8(sp)
    ld sp, 35*8(sp)
    # switch to the kernel's address space and run the glue's trap_handler on the kernel stack
    csrw satp, t0
    sfence.vma
    jr t1

# __restore, generated from kernel/src/trampoline.rt by tools/trampoline-asm, follows this file.
.noaltmacro
