#!/usr/bin/env python3
"""Check the patterns of the reference checker's ch8.py against several boots, and say which boot gives each.

Usage: python3 -I scripts/ch8.py CHECKDIR LOG...

ch8.py is meant for one boot of ch8_usertest, which fails on this kernel: it may have 97 processes at once, and there is room for 64, so
fork returns -1. The logs are of boots of other programs that together print every pattern. Each boot must have come to its end, with no panic
and, if it ran several programs, with exit code 0 for each of those that it says it started; none may print what ch8.py excludes; and each must give a pattern that no other gives.
"""

import pathlib
import re
import sys


def main() -> None:
    sys.path.insert(0, sys.argv[1])
    from ch8 import EXPECTED_8, NOT_EXPECTED_4b

    logs = {path.stem.removeprefix("qemu-"): path.read_text(errors="replace") for path in map(pathlib.Path, sys.argv[2:])}
    for name, log in logs.items():
        if "[kernel] the initial process exited" not in log or re.search("[Pp]anicked", log):
            raise SystemExit(f"ch8: {name} did not end well")
        started = len(re.findall("Usertests: Running", log))
        codes = re.findall(r"Usertests: Test .* exited with code (-?\d+)", log)
        if len(codes) != started or (name.endswith("usertest") and not codes):
            raise SystemExit(f"ch8: {name} started {started} programs and gives {len(codes)} exit codes")
        if any(code != "0" for code in codes):
            raise SystemExit(f"ch8: programs of {name} exited with {codes}")
        if found := [pattern for pattern in NOT_EXPECTED_4b if re.search(pattern, log)]:
            raise SystemExit(f"ch8: {name} printed {found}")
    needed = set()
    for pattern in sorted(EXPECTED_8):
        given = [name for name, log in logs.items() if re.search(pattern, log)]
        if not given:
            raise SystemExit(f"ch8: no boot printed <{pattern}>")
        if len(given) == 1:
            needed.update(given)
        print(f"  <{pattern}> from {', '.join(given)}")
    print(f"  not found in any: {', '.join(f'<{pattern}>' for pattern in NOT_EXPECTED_4b)}")
    if idle := logs.keys() - needed:
        raise SystemExit(f"ch8: {sorted(idle)} gave no pattern that another boot does not give")
    print(f"ch8.py: {len(EXPECTED_8) + len(NOT_EXPECTED_4b)} patterns, checked over {len(logs)} boots together. "
          "ch8_usertest alone fails: it needs about 97 processes at once, the kernel has room for 64, and fork returns -1.")


if __name__ == "__main__":
    main()
