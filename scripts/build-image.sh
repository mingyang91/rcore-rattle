#!/usr/bin/env bash
# Pack the files of a directory into an easy-fs image of 14000 blocks and an empty log of 64 blocks behind it, with the reference checker's packer and
# the official easy-fs (branch ch6 of rCore-Tutorial-v3), both at pinned commits. The packer is another implementation of the format than the
# kernel's, which checks the whole image when it boots.
#
# Usage: scripts/build-image.sh WORKDIR FILESDIR IMAGE
# WORKDIR is that of scripts/build-user.sh, which has cloned the checker into it. Each file of FILESDIR becomes a
# file of the root directory, under its name up to the last dot.
set -euo pipefail

EASYFS_REPO=https://github.com/rcore-os/rCore-Tutorial-v3.git
EASYFS_COMMIT=47bbec297476f0009b8b3ac99fc9fb11743bd837
TOOLCHAIN=nightly-2024-05-02

work=$(cd "${1:?WORKDIR}" && pwd)
files=$(cd "${2:?FILESDIR}" && pwd)
image=${3:?IMAGE}
# The packer writes into an existing file without cutting it, and a failed run must not leave an older image.
rm -f "$image"

clone=$work/easy-fs
[ -d "$clone/.git" ] || git init -q "$clone"
git -C "$clone" cat-file -e "$EASYFS_COMMIT^{commit}" 2>/dev/null || git -C "$clone" fetch -q --depth 1 "$EASYFS_REPO" "$EASYFS_COMMIT"
git -C "$clone" checkout -q --force "$EASYFS_COMMIT"
[ "$(git -C "$clone" rev-parse HEAD)" = "$EASYFS_COMMIT" ]

# A copy of what the packer is built from, so that cargo runs outside the clones. Its name has the two commits,
# so no file of another commit is in it.
pack=$work/pack-${EASYFS_COMMIT:0:12}-$(git -C "$work/checker" rev-parse --short=12 HEAD)
mkdir -p "$pack/easy-fs" "$pack/easy-fs-fuse/src" "$pack/easy-fs-fuse/.cargo" "$pack/easy-fs-fuse/vendor"
cp -r "$clone/easy-fs/Cargo.toml" "$clone/easy-fs/src" "$pack/easy-fs/"
cp "$clone/easy-fs-fuse/Cargo.toml" "$pack/easy-fs-fuse/"
cp "$work/checker/overwrite/easy-fs-fuse.rs" "$pack/easy-fs-fuse/src/main.rs"
cp "$work/checker/overwrite/fuse-Cargo.lock" "$pack/easy-fs-fuse/Cargo.lock"
cp "$work/checker/overwrite/user-config.toml" "$pack/easy-fs-fuse/.cargo/config.toml"
cp -r "$work/checker/vendor/fuse-vendor/." "$pack/easy-fs-fuse/vendor/"
(cd "$pack/easy-fs-fuse" && cargo "+$TOOLCHAIN" build --quiet --release --offline)

"$pack/easy-fs-fuse/target/release/easy-fs-fuse" -s "$files" -o "$image" > /dev/null
truncate -s $(((14000 + 64) * 512)) "$image"
