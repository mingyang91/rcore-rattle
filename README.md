# rcore-rattle

Personal experiment: formal verification of rCore ch4 with Rattle (`anthropics/rattle@3237c1496`,
community build). `.rt` files are the only source; `tools/rt2rs` erases contracts and ghost code to
produce the Rust that is deployed, and the kernel boots on `qemu-system-riscv64 -machine virt`.

- `AGENTS.md`: working rules, toolchain setup, verification and the budget.
- `TRUST.md`: the trust boundary, the glue register, the transcription list and every axiom.
- `kernel/`: the ch4 kernel as a Rattle crate with `src/`, `specs/` and `proofs/`.
- `os/src/`: the hand-written platform glue (assembly, linker script, SBI, HAL, trap path).
- `probes/sv39`: the M0 Sv39 probe, whose contracts move into the kernel in M2.
- `mutants/`: changes that must fail verification (`scripts/mutants.sh`).
- `docs/m0-report.md`, `docs/m1-report.md`: milestone reports.
