/* The kernel image for QEMU virt: loaded at 0x80200000, where OpenSBI jumps to. The trampoline
   has a page of its own, and the kernel stack starts the BSS. */
OUTPUT_ARCH(riscv)
ENTRY(_start)
BASE_ADDRESS = 0x80200000;

SECTIONS
{
    . = BASE_ADDRESS;
    skernel = .;

    stext = .;
    .text : {
        *(.text.entry)
        . = ALIGN(4K);
        strampoline = .;
        *(.text.trampoline);
        . = ALIGN(4K);
        *(.text .text.*)
    }

    . = ALIGN(4K);
    etext = .;
    srodata = .;
    .rodata : {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
    }

    . = ALIGN(4K);
    erodata = .;
    sdata = .;
    .data : {
        *(.data .data.*)
        *(.sdata .sdata.*)
    }

    . = ALIGN(4K);
    edata = .;
    sbss_with_stack = .;
    .bss : {
        *(.bss.stack)
        sbss = .;
        *(.bss .bss.*)
        *(.sbss .sbss.*)
    }

    . = ALIGN(4K);
    ebss = .;
    ekernel = .;

    /* __alltraps points stvec four bytes after the trap entry, and stvec takes multiples of four. This
       is checked here and not in Rust, where the compiler takes a function's address to be aligned. */
    ASSERT(__trap_entry % 4 == 0 && __kernel_trap == __trap_entry + 4, "the trap entries are misplaced")

    /* The sections that are not loaded. The build links with --orphan-handling=error, so a
       section that no rule names stops the build instead of landing somewhere unplanned. */
    .comment 0 : { *(.comment) }
    .riscv.attributes 0 : { *(.riscv.attributes) }
    .symtab 0 : { *(.symtab) }
    .strtab 0 : { *(.strtab) }
    .shstrtab 0 : { *(.shstrtab) }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
    }
}
