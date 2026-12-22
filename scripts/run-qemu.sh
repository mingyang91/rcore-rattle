#!/usr/bin/env bash
# Build the user tests and the kernel, boot it on QEMU's virt machine with the system OpenSBI, and
# check the serial output with the reference checker's patterns for ch4.
#
# Usage: scripts/run-qemu.sh WORKDIR   (WORKDIR as for scripts/build-user.sh)
# Leaves the serial output in WORKDIR/qemu-ch4.log. Fails unless every pattern of the checker's
# ch2b, ch3b, ch4b and ch4 files matches: the tests of those chapters are all in the image.
set -euo pipefail
cd "$(dirname "$0")/.."
# As scripts/build-kernel.sh does, but before scripts/build-user.sh may fail.
rm -f target/riscv/os
work=$(cd "${1:?WORKDIR}" && pwd)

scripts/build-user.sh "$work"
scripts/build-kernel.sh "$work/elf"

qemu-system-riscv64 --version | head -1
# -bios default is the firmware of the system's opensbi package. The kernel shuts the machine
# down through SBI SRST when every test has ended; the timeout stops a kernel that hangs.
timeout 120 qemu-system-riscv64 -machine virt -nographic -m 128M -bios default \
  -kernel target/riscv/os | tee "$work/qemu-ch4.log"

for chapter in ch2b ch3b ch4b ch4; do
  (cd "$work/check" && python3 "$chapter.py" < "$work/qemu-ch4.log" | tail -1)
done
