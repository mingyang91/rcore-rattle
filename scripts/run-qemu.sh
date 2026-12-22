#!/usr/bin/env bash
# Build the user tests and the kernel, boot it on QEMU's virt machine with the system OpenSBI, and
# check the serial output with the reference checker's patterns for ch5.
#
# Usage: scripts/run-qemu.sh WORKDIR   (WORKDIR as for scripts/build-user.sh)
# As the checker does, it boots once with ch5b_usertest and once with ch5_usertest as the initial
# process, and leaves the serial output in WORKDIR/qemu-ch5b.log and qemu-ch5.log. Fails unless every
# pattern of the checker's ch5b and ch5 files matches.
set -euo pipefail
cd "$(dirname "$0")/.."
# As scripts/build-kernel.sh does, but before scripts/build-user.sh may fail.
rm -f target/riscv/os
work=$(cd "${1:?WORKDIR}" && pwd)

scripts/build-user.sh "$work"
qemu-system-riscv64 --version | head -1

for chapter in ch5b ch5; do
  cp "$work/elf/${chapter}_usertest.elf" "$work/elf/ch5b_initproc.elf"
  scripts/build-kernel.sh "$work/elf"
  # -bios default is the firmware of the system's opensbi package. The kernel shuts the machine down
  # through SBI SRST when the initial process exits; the timeout stops a kernel that hangs.
  timeout 180 qemu-system-riscv64 -machine virt -nographic -m 128M -bios default \
    -kernel target/riscv/os | tee "$work/qemu-$chapter.log"
  (cd "$work/check" && python3 "$chapter.py" < "$work/qemu-$chapter.log" | tail -1)
done
