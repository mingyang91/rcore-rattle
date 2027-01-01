# rcore-rattle

Personal experiment: formal verification of rCore ch4, ch5 and parts of ch9, now its disk and a file system whose files can be made, written, linked and deleted, with Rattle (`anthropics/rattle@3237c1496`,
community build). `.rt` files are the only source; `tools/rt2rs` erases contracts and ghost code to
produce the Rust that is deployed, and the kernel boots on `qemu-system-riscv64 -machine virt`.

- `AGENTS.md`: working rules, toolchain setup, verification and the budget.
- `TRUST.md`: the trust boundary, the glue register, the transcription list and every axiom.
- `kernel/`: the kernel, ch5 with `sleep`, threads, mutexes, semaphores, condition variables, the search for deadlocks, pipes, `kill`, `sigaction`, `sigprocmask`, `sigreturn`, external interrupts and the console's input, reads of files that wait for the disk, `key_pressed`, `event_get` for the keyboard and the mouse, `framebuffer` and `framebuffer_flush` for the screen, answers to ARP requests on the network, UDP sockets with `connect`, TCP connections with `listen` and `accept`, `exec` with arguments, `dup`, `close`, `openat`, `read`, `write`, `linkat`, `unlinkat` and `fstat`, with programs loaded from the disk, as a Rattle crate with `src/`, `specs/` and `proofs/`.
- `fs/`: the file system, a crate of its own: the block cache, the check of a whole easy-fs image when it is mounted, and
  finding, reading, making, writing, emptying, linking and deleting files.
- `log/`: the write-ahead log, a crate of its own: what a call changes on the disk goes through the last 64 blocks of the disk in transactions, and a boot
  finishes or drops what a loss of power left there. A call is one transaction, and a `write` is one for each 8 KiB, also of the zeros that it puts in when it
  starts behind the end of the file; so a loss of power in the middle of a call leaves
  the files as they were before it or as they are after it, or a `write` after some of its pieces, or the end of a process after some of the files it frees.
- `os/src/`: the hand-written platform glue (assembly, linker script, SBI, HAL, trap path).
- `sail/`: the trampoline on Sail's RISC-V model. `sail/step` proves that a step of the kernel's CPU model is a step of
  Sail's, as far as the two tables use that model, and `sail/whole` that the two tables run on Sail's model from end
  to end. The model and the theorems about it are a translation from Lean, which the build fetches by its hash from
  `rcore-rattle-sail`.
- `tests/`: user programs of our own, for what the reference tests leave out (`scripts/run-qemu.sh`).
- `mutants/`: changes that must fail verification (`scripts/mutants.py`), and in `mutants/refused/` wrong uses of a borrow that the borrow checker
  must refuse (`scripts/refused.py`).
- `.github/workflows/`: on every PR and on main, CI checks the proofs, erases and compiles the kernel,
  boots it on QEMU, compares its trampoline with the proved tables, proves the trampoline on Sail's model and counts the budget; on main it also runs every mutant.
- `tools/trampoline-asm`, `scripts/check-trampoline.py`: print the trampoline's assembly from the proved tables, and
  compare the kernel image with them.
- `tools/frames`: runs the driver of the network device on the host, against a device that breaks the rules.
- `docs/trampoline-report.md`: the proof of the trampoline on a CPU model.
- `docs/sail-report.md`: the same on Sail's RISC-V model.
- `docs/m0-report.md` to `docs/m4-report.md`: milestone reports; M4's ends with a summary of ch4 and the known gaps.
- `docs/ch5-report.md`: processes, waitpid and stride scheduling.
- `docs/rounds-report.md`: what follows from the contracts for any number of traps in a row.
- `docs/disk-report.md`: the virtio block driver and the `fs` crate.
- `docs/io-report.md`: what `write` prints and `read` takes, and the shell.
- `docs/descriptors-report.md`: the descriptor table, dup and close.
- `docs/args-report.md`: `exec` with arguments.
- `docs/pipes-report.md`: pipes, and who waits for one and who is woken.
- `docs/kill-report.md`: `kill`, and the exit codes of a fault.
- `docs/signal-report.md`: signals that are held back and those that pend.
- `docs/handlers-report.md`: signal handlers, how the main thread enters one, and `sigreturn`.
- `docs/handler-rounds-report.md`: what the main thread gets back after its handlers, over any number of traps.
- `docs/irq-report.md`: external interrupts, and the bytes that come from the console.
- `docs/input-report.md`: the keyboard and the mouse.
- `docs/screen-report.md`: the screen.
- `docs/net-report.md`: the network device, the frames that the kernel takes, and its answers to ARP requests.
- `docs/udp-report.md`: UDP sockets: `connect`, and `read` and `write` on them.
- `docs/tcp-report.md`: TCP connections: `listen` and `accept`, what a connection does with a segment, and what is missing from RFC 9293.
- `docs/fence-report.md`: the order of the accesses to a device and the fences between them, and what is left to the glue.
- `docs/adisk-report.md`: reads of files that wait for the disk's interrupt.
- `docs/crash-report.md`: the log, and what a loss of power may leave of one transaction.
- `docs/crash-steps-report.md`: what it may leave in the middle of a system call.
- `docs/cut-report.md`: the test that cuts the power at every write and boots what is left.
- `docs/processes-report.md`: room for 128 processes.
- `docs/links-report.md`: links, unlinking and `fstat`.
- `docs/rwfs-report.md`: making, writing and emptying files.
- `docs/rofs-report.md`: the read-only file system, and programs loaded from it.
- `docs/mutants-report.md`: how the table of mutants became faster, and what each of its eleven jobs answers for.
