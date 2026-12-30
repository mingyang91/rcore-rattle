#!/usr/bin/env bash
# Build the user tests and the kernel, boot it on QEMU's virt machine with the system OpenSBI, and
# check the serial output with the reference checker's patterns for ch5, ch6, ch7 and ch8.
#
# Usage: scripts/run-qemu.sh WORKDIR [SUBSETS AGAIN]   (WORKDIR as for scripts/build-user.sh, the numbers as for scripts/crash.py)
# The programs are files of an easy-fs image on the disk (scripts/build-image.sh), and the kernel loads them
# from there; its initial process is the file ch7b_initproc.
# As the checker does, it boots once with ch5b_usertest and once with ch5_usertest as the initial
# process, and fails unless every pattern of the checker's ch5b and ch5 files matches. Those run neither
# every test of the earlier chapters nor every pattern of their files, so it then boots with each test
# left out as the initial process, and looks for the patterns left out. ch3_trace and ch4_trace1 need the
# system call trace, which ch5 has no more. It boots with ch8b_race_adder_atomic, which ch8 leaves out, with two tests of
# pipes and three of signals of ch7, and with this repository's own tests, tests/*.rs, too. Before all of these it boots with the real initial process, whose shell is that of ch7, and
# with the shell of ch8 and types commands into both shells (scripts/shell.py), and it types to tests/keys.rs too. For tests/input.rs scripts/input.py presses keys and moves the mouse,
# for tests/reads.rs scripts/reads.py makes the disk slow, for tests/screen.rs scripts/screen.py compares the picture of the display with what the program drew,
# and for tests/arp.rs, tests/datagrams.rs and tests/connections.rs scripts/net.py sends frames and compares what the machine sends. It answers the reference program udp too,
# and is the client of the reference program tcp_simplehttp and of tests/server.rs.
# The serial output is left in WORKDIR/qemu-NAME.log.
#
# Every boot that runs programs gets a disk of 14064 sectors, with the image packed anew and room for the log behind it, which must not change if the programs only
# read; one of those boots finds it write-protected. The checker's ch6b, ch6, ch7b, ch8b and ch8, ch6_file3, tests/writes.rs, tests/links.rs, tests/processes.rs,
# tests/signals.rs and tests/reads.rs write files. They boot a second time on the disk that the first run left, which the kernel accepts only if the whole image is still sound.
# tests/stuck.rs writes over the start of a file, and nothing else may change; it boots twice more. A kernel that cannot write to its disk
# must stop. A kernel that finds no disk, or one that fails to read, or an image that is broken (scripts/bad-images.py), must say so and
# stop, and must not have written to the disk. So must one whose disk has no room for a log. One whose log holds a transaction must finish it
# (scripts/log-images.py). A machine that ends in the middle of a write leaves a disk that the next boot accepts (scripts/cut.py). The disks that a loss of power may
# leave of tests/crash.rs, without some of the last writes, are made from a record of its writes, and each of them boots (scripts/crash.py). There are too many for all of
# them, so larger numbers than those that are the default here make a longer run that tries more.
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
unchanged() { # <name of the boot> [<image>]
  [ "$(sha256sum "${2:-$image}")" = "$before" ] || { echo "$1: the kernel wrote to the disk" >&2; exit 1; }
}
same_files() { # <an image> <another>: the blocks of the file system are the same, and neither log holds a transaction. Its other blocks may differ.
  cmp -n $((14001 * 512)) "$1" "$2"
  empty_log "$1"
}
empty_log() { # <an image>: the log holds no transaction.
  cmp -n 512 -i $((14000 * 512)):0 "$1" /dev/zero
}

scripts/build-kernel.sh
# tests/files.rs and ch6b_cat read it, and tests/stuck.rs writes over it: 200 numbers, which take three blocks.
for i in $(seq 0 199); do printf '[%04d]' "$i"; done > "$work/elf/filea"
pack
python3 -I scripts/shell.py files "$work/qemu-shell.log" "${machine[@]}" "${disk[@]}"
packed() { # <name of the program to run as the initial process>
  cp "$work/elf/$1.elf" "$work/elf/ch7b_initproc.elf"
  pack
}
packed ch8b_user_shell
python3 -I scripts/shell.py pipes "$work/qemu-shell-pipes.log" "${machine[@]}" "${disk[@]}"
packed keys
python3 -I scripts/shell.py keys "$work/qemu-keys.log" "${machine[@]}" "${disk[@]}"
unchanged keys

absent() { # <name> <pattern>
  if grep -q -- "$2" "$work/qemu-$1.log"; then echo "$1: found <$2>" >&2; exit 1; fi
}
# Every program that a usertest says it runs has ended, with exit code 0, and there is one. Three of ch6b and ch6 are meant to touch memory that they
# do not have, and the kernel ends them with -11. Nothing panicked, also in a child whose parent does not look.
all_well() { # <name>
  local log=$work/qemu-$1.log started ends wrong
  absent "$1" "[Pp]anicked"
  started=$(grep -ac "Usertests: Running " "$log" || true)
  # The name of a program ends with a NUL.
  ends=$(grep -aoE "Usertests: Test .* exited with code -?[0-9]+" "$log" | tr -d '\0' || true)
  [ -n "$ends" ] && [ "$(wc -l <<< "$ends")" -eq "$started" ] || { echo "$1: $started programs were started, and these ended: $ends" >&2; exit 1; }
  wrong=$(grep -vE "exited with code 0$|Test (ch4b_sbrk|ch4_mmap1|ch4_mmap2) +in Process [0-9]+ exited with code -11$" <<< "$ends" || true)
  [ -z "$wrong" ] || { echo "$1: $wrong" >&2; exit 1; }
}
stops() { # <name> <what the kernel says> [<argument of QEMU>...]
  timeout 60 "${machine[@]}" "${@:3}" > "$work/qemu-$1.log"
  grep "$2" "$work/qemu-$1.log"
  absent "$1" "Hello, world"
}
pack
stops no-disk "no disk that the kernel can use"
refuses() { # <name> <the sector that the disk does not read> <what the kernel says>
  stops "$1" "$3" -blockdev "driver=raw,node-name=disk,file.driver=blkdebug,\
file.image.driver=file,file.image.filename=$image,file.inject-error.0.event=read_aio,file.inject-error.0.sector=$2" "${slot[@]}"
  unchanged "$1"
}
refuses bad-log 14000 "the disk refuses to read the log"
refuses bad-disk 0 "the disk refuses to read a block"
truncate -s $((63 * 512)) "$work/small.img"
before=$(sha256sum "$work/small.img")
stops small-disk "the disk is too small or too large" -drive "file=$work/small.img,if=none,format=raw,id=disk" "${slot[@]}"
unchanged small-disk "$work/small.img"
mkdir -p "$work/bad"
broken=$(python3 -I scripts/bad-images.py "$image" "$work/bad")
for bad in $broken; do
  before=$(sha256sum "$bad")
  stops "$(basename "$bad" .img)" "no easy-fs image that is sound" -drive "file=$bad,if=none,format=raw,id=disk" "${slot[@]}"
  unchanged "$(basename "$bad" .img)" "$bad"
done

run() { # <name of the program that is the initial process> [<argument of QEMU>...]
  # The kernel shuts the machine down through SBI SRST when the initial process exits; the timeout stops a
  # kernel that hangs.
  timeout 180 "${machine[@]}" "${disk[@]}" "${@:2}" | tee "$work/qemu-$1.log"
}
ran() { # <the same> [<argument of QEMU>...]
  run "$@"
  grep -q "the initial process exited" "$work/qemu-$1.log"
  grep -q "Sectors of the disk: 0x00000000000036f0" "$work/qemu-$1.log"
}
boot() { # <the same> [<argument of QEMU>...]
  packed "$1"
  ran "$@"
  unchanged "$1"
}

for chapter in ch5b ch5; do
  boot ${chapter}_usertest
  (cd "$work/check" && python3 "$chapter.py" < "$work/qemu-${chapter}_usertest.log" | tail -1)
done
# The checker's patterns for ch6b, ch6, ch7b, ch8b and ch8, on a new disk and then on the one that this leaves.
for chapter in ch6b ch6 ch7b ch8b ch8; do
  packed ${chapter}_usertest
  for time in first second; do
    ran ${chapter}_usertest
    (cd "$work/check" && python3 $chapter.py < "$work/qemu-${chapter}_usertest.log" | tail -1)
    all_well ${chapter}_usertest
  done
done
# Files that are made and unlinked again and again leave no block behind. The blocks in use are the marks in the bitmap, without those of the root directory,
# which gets another one for every sixteenth name and keeps it. The size of the root directory comes second: a name takes the place of one that is gone.
usage() {
  python3 -I -c 'import struct, sys
image = open(sys.argv[1], "rb").read()
_, _, inode_bitmap, inodes, bitmap, blocks = struct.unpack_from("<6I", image)
(root,) = struct.unpack_from("<I", image, 512 * (1 + inode_bitmap))
start = 512 * (1 + inode_bitmap + inodes)
print(sum(byte.bit_count() for byte in image[start : start + 512 * bitmap]) - -(-root // 512), root)' "$image"
}
used() { usage | cut -d' ' -f1; }
packed ch6_file3
blocks=$(used)
sizes=()
for time in first second; do
  ran ch6_file3
  grep -q "Test mass open/unlink OK" "$work/qemu-ch6_file3.log"
  [ "$(used)" -eq "$blocks" ]
  sizes+=("$(usage | cut -d' ' -f2)")
done
[ "${sizes[0]}" -eq "${sizes[1]}" ] || { echo "ch6_file3: the root directory had ${sizes[0]} bytes after the first run and has ${sizes[1]} after the second" >&2; exit 1; }
packed links
ran links
grep -q "the links are as they should be" "$work/qemu-links.log"
blocks=$(used)
ran links
grep -q "the file without a name is gone" "$work/qemu-links.log"
# The file had 5000 bytes, so ten blocks.
[ "$(used)" -eq $((blocks - 10)) ]
# 128 processes at once, half of which make a file and unlink it.
packed processes
blocks=$(used)
for time in first second; do
  ran processes
  grep -q "the process table is as it should be" "$work/qemu-processes.log"
  [ "$(used)" -eq "$blocks" ]
done
# Signals that are held back, to children that have a file open without a name when one ends them, and at last to the initial process, which ends by it.
# The file is freed in a transaction, which is over when the machine goes off.
packed signals
blocks=$(used)
for time in first second; do
  ran signals
  grep -q "the signals are as they should be" "$work/qemu-signals.log"
  absent signals "[Pp]anicked"
  absent signals "did not end its process\|the initial process went on"
  [ "$(used)" -eq "$blocks" ]
  empty_log "$image"
done
packed writes
ran writes
grep -q "the files are written as they should be" "$work/qemu-writes.log"
ran writes
grep -q "the disk kept every file" "$work/qemu-writes.log"
packed writes
timeout 60 "${machine[@]}" "${disk[@]}" -set drive.disk.readonly=on > "$work/qemu-read-only.log"
grep "the disk refuses to write a block" "$work/qemu-read-only.log"
unchanged read-only
# The machine ends while the program writes. What it finds the next time is not what it left or expects, but the disk is sound.
for writes in 300 4000 16000; do
  packed writes
  timeout 180 python3 -I scripts/cut.py "Hello, world" $writes "$work/qemu-cut-$writes.log" "${machine[@]}" "${disk[@]}"
  ran writes
done
# The machine ends while a file grows up to where a write starts.
packed grows
timeout 180 python3 -I scripts/cut.py "the next write starts at" 100 "$work/qemu-cut-grows.log" "${machine[@]}" "${disk[@]}" -set drive.disk.throttling.iops-write=200
ran grows
grep -q "zeros and nothing else" "$work/qemu-grows.log"
packed crash
python3 -I scripts/crash.py "${2:-3}" "${3:-8}" "$image" "$work" "${machine[@]}" "${slot[@]}"
# A log that holds a transaction is finished when the kernel starts, and one whose head is damaged holds none.
packed args
cp "$image" "$work/good.img"
python3 -I scripts/log-images.py "$work/good.img" "$work"
for log in redone too-many outside; do
  cp "$work/log-$log.img" "$image"
  [ $log = redone ] || before=$(sha256sum "$image")
  ran args
  if [ $log = redone ]; then
    same_files "$image" "$work/good.img"
    before=$(sha256sum "$image")
    ran args
  fi
  unchanged "log-$log"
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
# Two of the tests that ch8_usertest runs, alone: one with 40 children at once, and the one of pipes.
boot ch5b_forktest
grep -q "forktest pass." "$work/qemu-ch5b_forktest.log"
boot ch7b_pipetest
grep -q "pipetest passed" "$work/qemu-ch7b_pipetest.log"
# Two tests that the checker's ch8 leaves out. The second one runs ch7b_pipe_large_test a thousand times.
boot ch8b_race_adder_atomic
grep -q "race adder using atomic test passed" "$work/qemu-ch8b_race_adder_atomic.log"
boot ch7b_run_pipe_test
[ "$(grep -c "pipe_large_test passed" "$work/qemu-ch7b_run_pipe_test.log")" -eq 1000 ]
grep -q "Iter 999 OK" "$work/qemu-ch7b_run_pipe_test.log"
# The course's tests of signals. A handler runs before the thread that it interrupted goes on.
in_order() { # <name> <pattern>...
  local names=$(IFS="|"; echo "${*:2}")
  [ "$(grep -oE "$names" "$work/qemu-$1.log")" = "$(printf '%s\n' "${@:2}")" ] || { echo "$1: its lines are not <$names>, once each and in this order" >&2; exit 1; }
}
boot ch7b_sig_simple
in_order ch7b_sig_simple "signal_simple: kill" "user_sig_test passed" "signal_simple: Done"
boot ch7b_sig_simple2
in_order ch7b_sig_simple2 "parent kill child" "user_sig_test passed" "child done" "parent Done"
# One of its eight parts sends the signal 1 << 19, which no kernel should take (TRUST.md), and says that it failed.
boot ch7b_sig_tests
[ "$(grep -cE "^OK[0-9]*!" "$work/qemu-ch7b_sig_tests.log")" -eq 7 ]
[ "$(grep -A3 "Testing kernel_sig_test_ignore" "$work/qemu-ch7b_sig_tests.log" | grep -c "^FAILED!")" -eq 1 ]
absent ch7b_sig_tests "[Pp]anicked"
boot handlers
grep -q "the handlers are as they should be" "$work/qemu-handlers.log"
absent handlers "[Pp]anicked"
boot pipes
grep -q "the pipes are as they should be" "$work/qemu-pipes.log"
boot threads
grep -q "thread calls test passed" "$work/qemu-threads.log"
# The process ends with its main thread, whatever its other threads do.
boot early_exit
grep -q "main thread exits" "$work/qemu-early_exit.log"
absent early_exit "woke too late"
boot kill
grep -q "kill does what it should" "$work/qemu-kill.log"
absent kill "kill came back"
boot barrier
grep -q "barrier test passed" "$work/qemu-barrier.log"
boot args
grep -q "exec arguments test passed" "$work/qemu-args.log"
boot locks
grep -q "lock calls test passed" "$work/qemu-locks.log"
boot deadlock
grep -q "deadlock calls test passed" "$work/qemu-deadlock.log"
# event_get on a machine with a keyboard and a mouse, on one with either alone, on one with neither, like all other boots here, and on one with another device
# in the slot of the keyboard.
packed input
for devices in both keyboard mouse none other; do
  python3 -I scripts/input.py $devices "$work/qemu-input-$devices.log" "${machine[@]}" "${disk[@]}"
  unchanged "input-$devices"
done
# Files are read from a slow disk, while others compute, read, write, and end; then from the disk that this leaves, which now cannot read two of the blocks.
packed reads
python3 -I scripts/reads.py slow "$image" "$work/qemu-reads-slow.log" "${machine[@]}" "${slot[@]}"
before=$(sha256sum "$image")
python3 -I scripts/reads.py errors "$image" "$work/qemu-reads-errors.log" "${machine[@]}" "${slot[@]}"
unchanged reads-errors
# framebuffer and framebuffer_flush on a machine with a display, on one without, on one with another device in its slot, and on one whose display has too little
# memory for the picture.
packed screen
for devices in display none other small; do
  python3 -I scripts/screen.py $devices "$work" "$work/qemu-screen-$devices.log" "${machine[@]}" "${disk[@]}"
  unchanged "screen-$devices"
done
# Frames for a machine with a network device, which answers requests for its address and nothing else; and machines without one, and with another device in its slot.
packed arp
for card in card none other; do
  python3 -I scripts/net.py $card "$work/qemu-net-$card.log" "${machine[@]}" "${disk[@]}"
  unchanged "net-$card"
done
# UDP sockets: whose datagram it is, how many a socket keeps, what waits, and who has it; without a network device; and the reference program, which talks to a host.
packed datagrams
python3 -I scripts/net.py datagrams "$work/qemu-net-datagrams.log" "${machine[@]}" "${disk[@]}"
unchanged net-datagrams
boot datagrams
grep -q "there is no network" "$work/qemu-datagrams.log"
packed udp
python3 -I scripts/net.py echo "$work/qemu-net-echo.log" "${machine[@]}" "${disk[@]}"
unchanged net-echo
# TCP: which segments a connection takes, what the kernel answers and sends, and who may accept, read and write; and a server that a client on this host talks to, the
# reference program's too.
packed connections
python3 -I scripts/net.py connections "$work/qemu-net-connections.log" "${machine[@]}" "${disk[@]}"
unchanged net-connections
packed server
python3 -I scripts/net.py server "$work/qemu-net-server.log" "${machine[@]}" "${disk[@]}"
unchanged net-server
packed tcp_simplehttp
python3 -I scripts/net.py http "$work/qemu-net-http.log" "$work/build/src/bin/tcp_simplehttp.rs" "${machine[@]}" "${disk[@]}"
unchanged net-http
# Two processes read each other's empty pipes. A third one sleeps, and until it ends the kernel must not give up.
packed crossed
run crossed
grep -A1 "the third process woke" "$work/qemu-crossed.log" | grep -q "every thread waits for another; nothing can run"
absent crossed "the initial process exited"
absent crossed "[Pp]anicked"
unchanged crossed
# Every thread waits for another. The kernel says so, once the last one that sleeps has woken, and stops the machine. It gives the
# firmware a failure as the reason, but QEMU exits with 0 here all the same.
waits_for_ever() {
  run stuck
  grep -A1 "the main thread woke" "$work/qemu-stuck.log" | grep -q "every thread waits for another; nothing can run"
  absent stuck "the initial process exited"
  absent stuck "[Pp]anicked"
}
packed stuck
blocks=$(used)
# The disk must then be as it was, but for the write that returned before: 600 bytes of `w` at the start of filea.
python3 -I -c '
import sys
disk, file = (open(path, "rb").read() for path in sys.argv[1:3])
for block, new in (file[:512], b"w" * 512), (file[512:1024], b"w" * 88 + file[600:1024]):
    assert disk.count(block) == 1, "a block of filea is not on the disk once"
    disk = disk.replace(block, new)
open(sys.argv[3], "wb").write(disk)' "$image" "$work/elf/filea" "$work/stuck.img"
waits_for_ever
same_files "$image" "$work/stuck.img"
# From the second boot on the threads also have a file of 5000 bytes open that has no name, so ten blocks more are in use. The third boot
# frees them before it makes such a file again, in the same place.
waits_for_ever
[ "$(used)" -eq $((blocks + 10)) ]
cp "$image" "$work/stuck.img"
waits_for_ever
same_files "$image" "$work/stuck.img"
echo "every boot passed"
