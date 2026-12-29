#!/usr/bin/env python3
"""Make disks whose log is not empty, out of one whose log is.

Usage: python3 -I scripts/log-images.py IMAGE DIR

IMAGE is one that scripts/build-image.sh made: an easy-fs image, and a log of 64 blocks. Block 0 of the log is its head: how many blocks it holds, and
where each belongs, a u64 each. Writes to DIR:
  log-redone.img     the superblock and the first block of the root directory are overwritten, and the log holds them. The kernel must put them back.
  log-too-many.img   the head names 64 blocks, more than there are slots. The log holds nothing.
  log-outside.img    the head names the superblock and itself, and the first slot is not the superblock. The log holds nothing.
"""

import pathlib
import struct
import sys

BLOCK = 512
LOG = 64


def main() -> None:
    good = pathlib.Path(sys.argv[1]).read_bytes()
    head = len(good) // BLOCK - LOG
    _, _, inode_bitmap = struct.unpack_from("<3I", good)
    (root,) = struct.unpack_from("<I", good, (1 + inode_bitmap) * BLOCK + 4)

    def save(name: str, image: bytearray, count: int, homes: list[int]) -> None:
        record = [count, *homes]
        struct.pack_into(f"<{len(record)}Q", image, head * BLOCK, *record)
        (pathlib.Path(sys.argv[2]) / f"log-{name}.img").write_bytes(image)

    redone = bytearray(good)
    for slot, home in enumerate((0, root), 1):
        redone[(head + slot) * BLOCK : (head + slot + 1) * BLOCK] = good[home * BLOCK : (home + 1) * BLOCK]
        redone[home * BLOCK : (home + 1) * BLOCK] = b"\xff" * BLOCK
    save("redone", redone, 2, [0, root])
    save("too-many", bytearray(good), 64, list(range(63)))
    save("outside", bytearray(good), 2, [0, head])


if __name__ == "__main__":
    main()
