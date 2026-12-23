#!/usr/bin/env bash
# Build the kernel image: the erased crates (scripts/rt2rs-check.sh) and the glue in os/src. The programs
# that it runs are files on its disk (scripts/build-image.sh).
#
# Usage: scripts/build-kernel.sh
# Leaves the kernel ELF at target/riscv/os.
set -euo pipefail
cd "$(dirname "$0")/.."
# A build that fails, for a bad argument too, must not leave an older image behind, which a check would
# take for the new one.
rm -f target/riscv/os target/riscv/trampoline.S
scripts/rt2rs-check.sh

# The trampoline's assembly, printed from the tables in the erased kernel crate.
rustc --edition 2024 -D warnings -o target/trampoline-asm tools/trampoline-asm/main.rs
target/trampoline-asm > target/riscv/trampoline.S

RCORE_TRAMPOLINE=$PWD/target/riscv/trampoline.S rustc --edition 2024 --crate-type bin --crate-name os \
  --target riscv64gc-unknown-none-elf -O -C overflow-checks=on -C panic=abort -D warnings \
  -C link-arg=-Tos/src/linker.ld -C link-arg=--orphan-handling=error --extern kernel=target/riscv/libkernel.rlib -L target/riscv \
  -o target/riscv/os os/src/main.rs
echo "kernel image: target/riscv/os"
