#!/usr/bin/env bash
# Download the community build of Rattle at upstream commit 3237c1496 and check it.
#
# Usage: scripts/fetch-toolchain.sh download <dir>   download the release assets into <dir>/dl
#        scripts/fetch-toolchain.sh install <dir>    check <dir>/dl, then unpack into <dir>/upstream
#        scripts/fetch-toolchain.sh source <dir>     clone upstream at the pinned commit into <dir>/upstream
#
# <dir>/dl must be new or hold only files this script downloaded. Every archive is checked against
# the hashes written below before it is unpacked, and every unpacked binary is checked again.
set -euo pipefail

RELEASE_URL=https://github.com/suryarajendhran/rattle-builds/releases/download/rattle-3237c1496
UPSTREAM_URL=https://github.com/anthropics/rattle.git
UPSTREAM_COMMIT=3237c1496bb7566637d2bacf51c67d8c984d4e56

# From the release notes of rattle-3237c1496, compared with its SHA256SUMS on 2026-12-21.
ARCHIVES="
509ed75e6e466a3a7220822d75ddd119bac5bd3feea1ca69dd84c620b00d9859  rattle-x86_64-unknown-linux-musl.tar.gz
5e7eba556b6e8ea40790132df99c77328b25a58ea0beb02f2bbf1f9613d0f785  checked.tar.gz
0577e8c03539574ce2291017006027e6756bff29cc5d8aee83af6c641acf88dd  notices.tar.gz
"
BINARIES="
f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0  rattle
d0c5009a2caf3a12c0257a93821281ee17e197efe77560d6b2658cbfbcccb6fe  antt
7709d3742e266f46716e9cf932f2281bdfcc743c7c82d41d82c4ab55b2328a17  antt-core
"

sha256_check() { # <dir> <list>
  local list
  list="$(mktemp)"
  grep . <<< "$2" > "$list"
  if command -v sha256sum > /dev/null; then
    (cd "$1" && sha256sum --check "$list")
  else
    (cd "$1" && shasum -a 256 --check "$list")
  fi
  rm -f "$list"
}

download() {
  local dl="$1/dl"
  mkdir -p "$dl"
  for name in SHA256SUMS rattle-x86_64-unknown-linux-musl.tar.gz checked.tar.gz notices.tar.gz; do
    [ -f "$dl/$name" ] || curl -fL --retry 3 -sS -o "$dl/$name" "$RELEASE_URL/$name"
  done
  # The published list must agree with the hashes pinned above.
  for name in rattle-x86_64-unknown-linux-musl.tar.gz checked.tar.gz notices.tar.gz; do
    if [ "$(grep "  $name\$" <<< "$ARCHIVES")" != "$(grep "  $name\$" "$dl/SHA256SUMS")" ]; then
      echo "SHA256SUMS disagrees with the pinned hash of $name" >&2
      exit 1
    fi
  done
  sha256_check "$dl" "$ARCHIVES"
}

source_tree() {
  local up="$1/upstream"
  [ -d "$up/.git" ] || git clone -q "$UPSTREAM_URL" "$up"
  git -C "$up" checkout -q "$UPSTREAM_COMMIT"
  [ "$(git -C "$up" rev-parse HEAD)" = "$UPSTREAM_COMMIT" ]
}

install() {
  local dl="$1/dl" up="$1/upstream" tmp
  sha256_check "$dl" "$ARCHIVES"
  [ "$(git -C "$up" rev-parse HEAD)" = "$UPSTREAM_COMMIT" ]
  tmp="$(mktemp -d "$1/unpack.XXXXXX")"
  tar -xzf "$dl/rattle-x86_64-unknown-linux-musl.tar.gz" -C "$tmp"
  sha256_check "$tmp/rattle-x86_64-unknown-linux-musl" "$BINARIES"
  mkdir -p "$up/rattle/build" "$up/antt/bin"
  cp "$tmp/rattle-x86_64-unknown-linux-musl/rattle" "$up/rattle/build/rattle"
  cp "$tmp/rattle-x86_64-unknown-linux-musl/antt" "$tmp/rattle-x86_64-unknown-linux-musl/antt-core" "$up/antt/bin/"
  chmod 755 "$up/rattle/build/rattle" "$up/antt/bin/antt" "$up/antt/bin/antt-core"
  rm -rf "$up/rattle/build/checked"
  tar -xzf "$dl/checked.tar.gz" -C "$up/rattle/build"
  rm -rf "$tmp"
}

case "${1:-}" in
  download) download "${2:?dir}" ;;
  install) install "${2:?dir}" ;;
  source) source_tree "${2:?dir}" ;;
  *) sed -n '2,9p' "$0" >&2; exit 2 ;;
esac
