#!/usr/bin/env bash
# Build the user tests and the kernel, boot it on QEMU's virt machine with the system OpenSBI, and
# check the serial output with the reference checker's patterns for ch5.
#
# Usage: scripts/run-qemu.sh WORKDIR   (WORKDIR as for scripts/build-user.sh)
# The programs are files of an easy-fs image on the disk (scripts/build-image.sh), and the kernel loads them
# from there; its initial process is the file ch6b_initproc.
# As the checker does, it boots once with ch5b_usertest and once with ch5_usertest as the initial
# process, and fails unless every pattern of the checker's ch5b and ch5 files matches. Those run neither
# every test of the earlier chapters nor every pattern of their files, so it then boots with each test
# left out as the initial process, and looks for the patterns left out. ch3_trace and ch4_trace1 need the
# system call trace, which ch5 has no more. It boots with this repository's own test, tests/sleep.rs, too. Before all of these it boots with the real initial process and
# types commands into its shell (scripts/shell.py). The serial output is left in WORKDIR/qemu-NAME.log.
#
# Every boot that runs programs gets a disk of 14000 sectors with the image packed anew. The kernel only reads from
# it, so it must not change; one boot finds it write-protected. A kernel that finds no disk, or one that fails to read, or an
# image that is broken (scripts/bad-images.py), must say so and stop.
set -euo pipefail
cd "$(dirname "$0")/.."
# As scripts/build-kernel.sh does, but before scripts/build-user.sh may fail.
rm -f target/riscv/os
work=$(cd "${1:?WORKDIR}" && pwd)

scripts/build-user.sh "$work"
qemu-system-riscv64 --version | head -1

# -bios default is the firmware of the system's opensbi package.
machine=(qemu-system-riscv64 -machine virt -nographic -m 128M -bios default -kernel target/riscv/os)
# The kernel looks for its disk in the last of the eight virtio-mmio slots (DISK_REGISTERS in kernel/src/config.rt).
slot=(-device virtio-blk-device,drive=disk,bus=virtio-mmio-bus.7)
image=$work/disk.img
disk=(-drive "file=$image,if=none,format=raw,id=disk" "${slot[@]}")
pack() { # the files of WORKDIR/elf into the image
  scripts/build-image.sh "$work" "$work/elf" "$image"
  before=$(sha256sum "$image")
}
unchanged() { # <name of the boot>
  [ "$(sha256sum "$image")" = "$before" ] || { echo "$1: the kernel wrote to the disk" >&2; exit 1; }
}

scripts/build-kernel.sh
# tests/files.rs and ch6b_cat read it: 200 numbers, which take three blocks.
for i in $(seq 0 199); do printf '[%04d]' "$i"; done > "$work/elf/filea"
pack
python3 -I scripts/shell.py "$work/qemu-shell.log" "${machine[@]}" "${disk[@]}"
unchanged shell

absent() { # <name> <pattern>
  if grep -q -- "$2" "$work/qemu-$1.log"; then echo "$1: found <$2>" >&2; exit 1; fi
}
stops() { # <name> <what the kernel says> [<argument of QEMU>...]
  timeout 60 "${machine[@]}" "${@:3}" > "$work/qemu-$1.log"
  grep "$2" "$work/qemu-$1.log"
  absent "$1" "Hello, world"
}
stops no-disk "no disk that the kernel can use"
stops bad-disk "the disk refuses to read a block" -blockdev "driver=raw,node-name=disk,file.driver=blkdebug,\
file.image.driver=file,file.image.filename=$image,file.inject-error.0.event=read_aio" "${slot[@]}"
unchanged bad-disk
mkdir -p "$work/bad"
broken=$(python3 -I scripts/bad-images.py "$image" "$work/bad")
for bad in $broken; do
  stops "$(basename "$bad" .img)" "no easy-fs image that is sound" -drive "file=$bad,if=none,format=raw,id=disk" "${slot[@]}"
done

boot() { # <name of the program to run as the initial process> [<argument of QEMU>...]
  cp "$work/elf/$1.elf" "$work/elf/ch6b_initproc.elf"
  pack
  # The kernel shuts the machine down through SBI SRST when the initial process exits; the timeout stops a
  # kernel that hangs.
  timeout 180 "${machine[@]}" "${disk[@]}" "${@:2}" | tee "$work/qemu-$1.log"
  unchanged "$1"
  grep -q "the initial process exited" "$work/qemu-$1.log"
  grep -q "Sectors of the disk: 0x00000000000036b0" "$work/qemu-$1.log"
}

for chapter in ch5b ch5; do
  boot ${chapter}_usertest
  (cd "$work/check" && python3 "$chapter.py" < "$work/qemu-${chapter}_usertest.log" | tail -1)
done
# From the checker's ch4.py: ch4_mmap1 and ch4_mmap2 go past what they may reach.
absent ch5_usertest "Should cause error"
for name in ch2b_bad_address ch2b_bad_instructions ch2b_bad_register; do
  boot $name
  absent $name "FAIL: T.T"
done
# The write-protected disk.
boot ch5b_forktest2 -set drive.disk.readonly=on
grep -q "forktest2 test passed" "$work/qemu-ch5b_forktest2.log"
# Each of the 31 nodes of a binary tree of depth 4 prints its path once.
boot ch5b_forktree
[ "$(grep -oE 'pid[0-9]+: [01]*' "$work/qemu-ch5b_forktree.log" | sed 's/.*: //' | sort -u | wc -l)" -eq 31 ]
# The initial process and its children sleep all at once, and the children wake in the order of their times.
boot sleep
grep -q "sleep test passed" "$work/qemu-sleep.log"
[ "$(grep -oE 'woke after [0-9]+' "$work/qemu-sleep.log" | tr -dc '0-9\n' | tr '\n' ' ')" = "300 600 900 " ]
echo "every boot passed"
