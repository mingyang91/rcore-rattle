#!/usr/bin/env bash
# Erase the crates fs, log and kernel into target/gen, check that each generated file has exactly its .rt
# file's tokens without the annotations, and compile the crates as libraries for the kernel's
# target into target/riscv. Then run the driver of the network device on the host (tools/frames).
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test --quiet --manifest-path tools/rt2rs/Cargo.toml
cargo build --quiet --release --manifest-path tools/rt2rs/Cargo.toml
rt2rs=tools/rt2rs/target/release/rt2rs

rm -rf target/gen
mkdir -p target/riscv
# Each crate uses those before it.
uses=()
for crate in fs log kernel; do
  for source in $(cd "$crate/src" && find . -name '*.rt' | sort); do
    out="target/gen/$crate/${source%.rt}.rs"
    mkdir -p "$(dirname "$out")"
    flag=()
    [ "$source" = ./lib.rt ] && flag=(--root)
    "$rt2rs" erase "${flag[@]}" "$crate/src/$source" "$out"
    "$rt2rs" check "${flag[@]}" "$crate/src/$source" "$out"
  done
  # A panic must stop the kernel where Rattle's Rust dialect panics, so overflow checks stay on.
  rustc --edition 2024 --crate-type lib --crate-name "$crate" --target riscv64gc-unknown-none-elf \
    -O -C overflow-checks=on -C panic=abort -D warnings \
    "${uses[@]}" --out-dir target/riscv "target/gen/$crate/lib.rs"
  uses+=(--extern "$crate=target/riscv/lib$crate.rlib")
  echo "erased, checked and compiled: $crate"
done

rustc --edition 2024 -C overflow-checks=on -D warnings -o target/frames tools/frames/main.rs
target/frames
