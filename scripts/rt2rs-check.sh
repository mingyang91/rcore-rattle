#!/usr/bin/env bash
# Erase every probe's .rt into os/src/gen, check that each generated file has exactly the .rt's
# tokens without the annotations, and compile the result for the kernel's target.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test --quiet --manifest-path tools/rt2rs/Cargo.toml
cargo build --quiet --release --manifest-path tools/rt2rs/Cargo.toml
rt2rs=tools/rt2rs/target/release/rt2rs

mkdir -p os/src/gen
for source in probes/*/src/lib.rt; do
  crate=$(cut -d/ -f2 <<< "$source")
  "$rt2rs" erase "$source" "os/src/gen/$crate.rs"
  "$rt2rs" check "$source" "os/src/gen/$crate.rs"
  echo "erased and checked: $source"
done

mkdir -p target/os
rustc --edition 2024 --crate-type lib --target riscv64gc-unknown-none-elf -O -D warnings \
  --out-dir target/os os/src/lib.rs
echo "compiled: target/os/$(ls target/os)"
