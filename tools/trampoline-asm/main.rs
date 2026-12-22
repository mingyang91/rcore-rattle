//! Prints the trampoline's assembly from the tables in the erased kernel/src/trampoline.rt, the file
//! that is compiled into the kernel too. scripts/build-kernel.sh compiles and runs it on the host,
//! after rt2rs.

#[path = "../../target/gen/kernel/trampoline.rs"]
mod trampoline;

use trampoline::{Code, Csr, Instr, code};

fn csr(c: Csr) -> &'static str {
    match c {
        Csr::Satp => "satp",
        Csr::Stvec => "stvec",
        Csr::Sscratch => "sscratch",
        Csr::Sstatus => "sstatus",
        Csr::Sepc => "sepc",
    }
}

fn table(name: &str, instructions: &[Instr]) {
    println!("    .globl {name}\n{name}:");
    for &instruction in instructions {
        match instruction {
            Instr::Csrrw(rd, c, rs) => println!("    csrrw x{rd}, {}, x{rs}", csr(c)),
            Instr::Csrr(rd, c) => println!("    csrr x{rd}, {}", csr(c)),
            Instr::SfenceVma => println!("    sfence.vma"),
            Instr::Addi(rd, rs, imm) => println!("    addi x{rd}, x{rs}, {imm}"),
            Instr::Ld(rd, offset, rs) => println!("    ld x{rd}, {offset}(x{rs})"),
            Instr::Sd(rv, offset, rs) => println!("    sd x{rv}, {offset}(x{rs})"),
            Instr::Jr(rs) => println!("    jr x{rs}"),
            Instr::Sret => println!("    sret"),
        }
    }
}

fn main() {
    let Code { alltraps, restore } = code();
    // norvc: the model's instructions are four bytes each. norelax: the linker keeps them as they are.
    println!("    .section .text.trampoline\n    .option push\n    .option norvc\n    .option norelax\n    .balign 4");
    table("__alltraps", &alltraps);
    table("__restore", &restore);
    println!("    .globl __trampoline_end\n__trampoline_end:\n    .option pop");
}
