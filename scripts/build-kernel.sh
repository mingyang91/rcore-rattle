#!/usr/bin/env bash
# Build the kernel image: the erased kernel crate (scripts/rt2rs-check.sh), the user tests that
# link_app.S places in the image, and the glue in os/src.
#
# Usage: scripts/build-kernel.sh ELFDIR   (ELFDIR/NAME.elf from scripts/build-user.sh)
# Leaves the kernel ELF at target/riscv/os.
set -euo pipefail
cd "$(dirname "$0")/.."
# A build that fails, for a bad argument too, must not leave an older image behind, which a check would
# take for the new one.
rm -f target/riscv/os target/riscv/trampoline.S
elf_dir=$(cd "${1:?ELFDIR}" && pwd)

scripts/rt2rs-check.sh

shopt -s nullglob
apps=("$elf_dir"/*.elf)
[ ${#apps[@]} -gt 0 ] || { echo "no applications in $elf_dir" >&2; exit 1; }
for app in "${apps[@]}"; do
  # The kernel reads a name of at most 63 bytes from user memory, and the assembler reads escapes in it.
  [[ "$(basename "$app" .elf)" =~ ^[A-Za-z0-9_]{1,63}$ ]] || { echo "not an application name: $app" >&2; exit 1; }
done
# _num_app, then the start and the end of each blob, as u64 values. Each application is two blobs, its
# name and its ELF image (kernel/src/loader.rt, find).
link_app=$PWD/target/riscv/link_app.S
{
  printf '    .section .data\n    .align 3\n    .global _num_app\n_num_app:\n    .quad %d\n' "$((2 * ${#apps[@]}))"
  for i in "${!apps[@]}"; do printf '    .quad name_%d, name_%d_end, app_%d, app_%d_end\n' "$i" "$i" "$i" "$i"; done
  for i in "${!apps[@]}"; do
    printf 'name_%d:\n    .ascii "%s"\nname_%d_end:\n' "$i" "$(basename "${apps[$i]}" .elf)" "$i"
    printf '    .align 3\napp_%d:\n    .incbin "%s"\napp_%d_end:\n' "$i" "${apps[$i]}" "$i"
  done
} > "$link_app"

# The trampoline's assembly, printed from the tables in the erased kernel crate.
rustc --edition 2024 -D warnings -o target/trampoline-asm tools/trampoline-asm/main.rs
target/trampoline-asm > target/riscv/trampoline.S

RCORE_TRAMPOLINE=$PWD/target/riscv/trampoline.S RCORE_LINK_APP=$link_app rustc --edition 2024 --crate-type bin --crate-name os \
  --target riscv64gc-unknown-none-elf -O -C overflow-checks=on -C panic=abort -D warnings \
  -C link-arg=-Tos/src/linker.ld -C link-arg=--orphan-handling=error --extern kernel=target/riscv/libkernel.rlib -L target/riscv \
  -o target/riscv/os os/src/main.rs
echo "kernel image: target/riscv/os, with ${#apps[@]} applications"
