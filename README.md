# rcore-rattle

Personal experiment: formal verification of rCore ch4 with Rattle (`anthropics/rattle@3237c1496`,
community build). `.rt` files are the only source; `tools/rt2rs` erases contracts and ghost code to
produce the Rust that is deployed.

- `AGENTS.md`: working rules, toolchain setup and the budget.
- `TRUST.md`: the trust boundary, the transcription list and every axiom.
- `docs/m0-report.md`: results of milestone M0 (three probes and rt2rs).
- `probes/`: the M0 probes, each a Rattle crate with `src/`, `specs/` and `proofs/`.
- `mutants/`: changes that must fail verification (`scripts/mutants.sh`).
