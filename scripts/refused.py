#!/usr/bin/env python3
"""Check that Rattle's borrow checker refuses each wrong use of a borrow, for the reason that the table gives.

Usage: python3 -I scripts/refused.py [mutants/refused/NAME.tsv ...]

scripts/mutants.py is for mistakes that fail at a goal. These are refused before Rattle comes to any goal, and so would a typing error or the
name of a method that is no more. So a line gives the whole reason, and beside the wrong use a right one, its twin. The fields, separated by tabs,
are: a file of the kernel, the wrong use as a sed expression (GNU sed), the error, the code that the error points at, to the end of its line, the
code whose borrow is in its way, the twin as a sed expression, and what the wrong use breaks. Without a file, every table of mutants/refused/ runs.

A wrong use is refused if its check fails with this one error, at this code, for this borrow, and names no goal and nothing else. Its twin has to pass the
whole proof of the kernel. The script fails unless every wrong use is refused and every twin passes. Twins use a cache that the sources
without an edit have filled, as in scripts/mutants.py.
"""

import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the checkout
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mutants

REASON = re.compile(
    r"error: (?P<error>[^\n]*)\n *--> (?P<file>[^\n:]*):(?P<line>\d+):(?P<column>\d+)\n[^\n]*\n[^\n]*\n[^\n]*\n"
    r"note: the borrow is at (?P<owner>[^\n:]*):(?P<from_line>\d+):(?P<from_column>\d+)\n"
)


def reason(log: str, folder: pathlib.Path) -> tuple[str, str, str] | None:
    """The error, the code that it points at and the code of the borrow, if the log has one error and that is of this form."""
    found = REASON.search(log)
    if not found or len(re.findall(r"^error", log, re.M)) != 1 or "found 1 error\n" not in log or mutants.failing(log, folder):
        return None

    def code(file: str, line: str, column: str) -> str:
        return (folder / file).read_text().split("\n")[int(line) - 1][int(column) - 1:]

    return found["error"], code(found["file"], found["line"], found["column"]), code(found["owner"], found["from_line"], found["from_column"])


def main() -> None:
    tables = [pathlib.Path(name) for name in sys.argv[1:]] or sorted((mutants.ROOT / "mutants/refused").glob("*.tsv"))
    rows = [line.split("\t") for table in tables for line in table.read_text().split("\n") if line and line[0] != "#"]
    if not rows or any(len(row) != 7 or not all(row) for row in rows):
        raise SystemExit("the tables have no line, or a line without seven fields that all have text")

    subprocess.run(["bazel", "build", *(f"//{crate}:{crate}.dev" for crate in mutants.CRATES)], cwd=mutants.ROOT, check=True)
    (mutants.ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=mutants.ROOT / "target", prefix="refused-") as work:
        checker = mutants.Checker(pathlib.Path(work), mutants.available() * 3 // 4)

        def run(name: str, file: str, expression: str, cache: pathlib.Path | None) -> tuple[int, str, pathlib.Path]:
            folder = checker.lay(pathlib.Path(work, name), "kernel")
            subprocess.run(["sed", "-i", "-e", expression, folder / file], check=True)
            if (folder / file).read_text() == (mutants.ROOT / file).read_text():
                raise SystemExit(f"not applied: {file}: {expression}")
            if cache:
                shutil.copytree(cache, folder / "state")
            code, log = checker.trial(folder, "kernel", mutants.CORES)
            return code, log, folder

        good = 0
        for number, (file, wrong, error, at, borrow, _, breaks) in enumerate(rows):
            code, log, folder = run(f"wrong-{number}", file, wrong, None)
            refused = code != 0 and reason(log, folder) == (error, at, borrow)
            good += refused
            print(f"{'refused' if refused else 'NOT REFUSED AS EXPECTED'}: {breaks}\n{log.strip()}\n", flush=True)
        cache = checker.warm("kernel")
        for number, (file, _, _, _, _, twin, breaks) in enumerate(rows):
            began = time.monotonic()
            code, log, _ = run(f"twin-{number}", file, twin, cache)
            good += code == 0
            print(f"{'passes' if code == 0 else 'TWIN FAILS'}: the twin of: {breaks} ({time.monotonic() - began:.1f} s)", flush=True)
            if code != 0:
                print(log)
    print(f"{good} as expected of {2 * len(rows)} checks")
    sys.exit(good != 2 * len(rows))


if __name__ == "__main__":
    main()
