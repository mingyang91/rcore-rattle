#!/usr/bin/env python3
"""Make copies of an easy-fs image, each broken in one way that the kernel must find when it checks the image.

Usage: python3 -I scripts/bad-images.py IMAGE DIR

IMAGE is one that scripts/build-image.sh made, so the first two entries of its root directory name files that have bytes.
Writes DIR/WHAT.img for each way, and prints the paths.
"""

import pathlib
import struct
import sys

BLOCK = 512


def main() -> None:
    good = pathlib.Path(sys.argv[1]).read_bytes()

    def word(at: int) -> int:
        return struct.unpack_from("<I", good, at)[0]

    # The superblock: the magic number, the blocks in all, and those of the inode bitmap, the inodes, the data bitmap and
    # the data.
    _, _, inode_bitmap, inode_area, data_bitmap, data_area = struct.unpack_from("<6I", good)
    inodes = 1 + inode_bitmap
    marks = inodes + inode_area
    data = marks + data_bitmap

    def inode(k: int) -> int:  # where inode k starts: its size, then the numbers of its blocks
        return inodes * BLOCK + 128 * k

    def entry(i: int) -> int:  # where entry i of the root directory starts, for i < 16: the name, then the inode
        return word(inode(0) + 4) * BLOCK + 32 * i

    first, second = word(entry(0) + 28), word(entry(1) + 28)

    def flip(image: bytearray, block: int) -> None:  # the mark of a data block
        image[marks * BLOCK + (block - data) // 8] ^= 1 << (block - data) % 8

    def unmarked(image: bytearray) -> None:  # a block of a file is not marked
        flip(image, word(inode(first) + 4))

    def lost(image: bytearray) -> None:  # the last data block is marked, and no file has it
        flip(image, data + data_area - 1)

    def lost_and_nameless(image: bytearray) -> None:  # the same, and there is a file without a name, which the kernel would free
        lost(image)
        image[entry(1)] = 0

    def shared(image: bytearray) -> None:  # two files have the same block, and the marks are right for the rest
        struct.pack_into("<I", image, inode(second) + 4, word(inode(first) + 4))
        flip(image, word(inode(second) + 4))

    def same_name(image: bytearray) -> None:
        image[entry(1) : entry(1) + 28] = good[entry(0) : entry(0) + 28]

    def too_long(image: bytearray) -> None:  # a size that reaches past the blocks of the file
        struct.pack_into("<I", image, inode(first), word(inode(first)) + BLOCK)

    def without_log(image: bytearray) -> None:  # the disk ends with the image, so the log would lie on its last blocks
        del image[-64 * BLOCK :]

    for break_it in (unmarked, lost, lost_and_nameless, shared, same_name, too_long, without_log):
        image = bytearray(good)
        break_it(image)
        path = pathlib.Path(sys.argv[2]) / f"{break_it.__name__}.img"
        path.write_bytes(image)
        print(path)


if __name__ == "__main__":
    main()
