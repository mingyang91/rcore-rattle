//! Prints the assembly of `__restore` from the table in the erased kernel/src/trampoline.rt, the
//! file that is compiled into the kernel too. scripts/build-kernel.sh compiles and runs it on the
//! host, after rt2rs.

#[path = "../../target/gen/kernel/trampoline.rs"]
mod trampoline;

use trampoline::{Csr, Instr, restore};

fn csr(c: Csr) -> &'static str {
    match c {
        Csr::Satp => "satp",
        Csr::Sscratch => "sscratch",
        Csr::Sstatus => "sstatus",
        Csr::Sepc => "sepc",
    }
}

fn main() {
    // norvc: the model's instructions are four bytes each.
    println!("    .section .text.trampoline");
    println!("    .globl __restore\n    .globl __trampoline_end");
    println!("    .option push\n    .option norvc\n    .balign 4\n__restore:");
    for instruction in restore() {
        match instruction {
            Instr::Csrw(c, rs) => println!("    csrw {}, x{rs}", csr(c)),
            Instr::SfenceVma => println!("    sfence.vma"),
            Instr::Mv(rd, rs) => println!("    mv x{rd}, x{rs}"),
            Instr::Ld(rd, offset, rs) => println!("    ld x{rd}, {offset}(x{rs})"),
            Instr::Sret => println!("    sret"),
        }
    }
    println!("__trampoline_end:\n    .option pop");
}
