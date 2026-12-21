#!/usr/bin/env bash
# Erase every Rattle crate (kernel/ and each probe) into target/gen/CRATE, check that each
# generated file has exactly its .rt file's tokens without the annotations, and compile each
# crate as a library for the kernel's target into target/riscv.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test --quiet --manifest-path tools/rt2rs/Cargo.toml
cargo build --quiet --release --manifest-path tools/rt2rs/Cargo.toml
rt2rs=tools/rt2rs/target/release/rt2rs

rm -rf target/gen
mkdir -p target/riscv
for root in kernel probes/*; do
  crate=$(basename "$root")
  for source in $(cd "$root/src" && find . -name '*.rt' | sort); do
    out="target/gen/$crate/${source%.rt}.rs"
    mkdir -p "$(dirname "$out")"
    flag=()
    [ "$source" = ./lib.rt ] && flag=(--root)
    "$rt2rs" erase "${flag[@]}" "$root/src/$source" "$out"
    "$rt2rs" check "${flag[@]}" "$root/src/$source" "$out"
  done
  # A panic must stop the kernel where Rattle's Rust dialect panics, so overflow checks stay on.
  rustc --edition 2024 --crate-type lib --crate-name "$crate" --target riscv64gc-unknown-none-elf \
    -O -C overflow-checks=on -C panic=abort -D warnings \
    --out-dir target/riscv "target/gen/$crate/lib.rs"
  echo "erased, checked and compiled: $root"
done
