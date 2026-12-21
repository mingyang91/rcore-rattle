#!/usr/bin/env python3
"""The scale budget gate: count the tokens of every tracked file and compare them with budget.toml.

Usage: python3 -I scripts/budget.py [--base REV] [--summary FILE]

How a file is counted:
  .rs, .sh, .py                      the `tokens` metric of bca 2.6.0
  .rt                                bca on a copy named .rs; Rattle is a Rust dialect, and bca's Rust
                                     parser recovers from the contract syntax
  BUILD.bazel, MODULE.bazel, .bzl    bca on a copy named .py, since Starlark is Python's syntax
  .antt and any other file           the lexical count below: comments dropped, then each string
                                     literal, word (letters, digits, _ ? ' -) and other character is
                                     one token
  .md                                documents, not counted
Code is .rs, .rt and .antt, against [cap] code_tokens; the rest is against [cap] other_tokens.
So tools/rt2rs, written in Rust, counts as code, and the mutant tables (mutants/*.tsv) count as
other. The .rs files that rt2rs generates are not tracked, so they are not counted. The owner
confirmed these rules on 2026-12-21.

With --base, the files of that commit are counted too, and the summary gets the old readings.
The summary is a TSV with the columns scope, key, old, new, delta and limit.
"""

import argparse
import json
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

CODE_SUFFIXES = {".rs", ".rt", ".antt"}
DOCUMENT_SUFFIXES = {".md"}
BCA_AS_IS = {".rs", ".sh", ".py"}
STARLARK_NAMES = {"BUILD.bazel", "MODULE.bazel"}

COMMENTS = {
    ".antt": [r"\{-.*?-\}", r"--[^\n]*"],
    ".ld": [r"/\*.*?\*/", r"//[^\n]*"],
    ".S": [r"/\*.*?\*/", r"//[^\n]*", r"#[^\n]*"],
}
HASH_COMMENTS = [r"#[^\n]*"]
TOKEN = re.compile(r'"(?:[^"\\\n]|\\.)*"|\w[\w?\'-]*|\S')


def tracked_files(root: pathlib.Path) -> list[str]:
    listing = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, check=True)
    return sorted(name for name in listing.stdout.decode().split("\0") if name)


def bca_name(name: str) -> str | None:
    """The name of the copy that bca counts, or None if bca does not count this file."""
    path = pathlib.PurePosixPath(name)
    if path.suffix in BCA_AS_IS:
        return name
    if path.suffix == ".rt":
        return name + ".rs"
    if path.name in STARLARK_NAMES or path.suffix == ".bzl":
        return name + ".py"
    return None


def lexical_tokens(text: str, suffix: str) -> int:
    for comment in COMMENTS.get(suffix, HASH_COMMENTS):
        text = re.sub(comment, " ", text, flags=re.DOTALL)
    return len(TOKEN.findall(text))


def bca_tokens(root: pathlib.Path, names: dict[str, str]) -> dict[str, int]:
    """Runs bca once over copies of the files, and gives each original name its count."""
    with tempfile.TemporaryDirectory() as scratch:
        for name, copy in names.items():
            target = pathlib.Path(scratch, copy)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / name, target)
        run = subprocess.run(
            ["bca", "metrics", "--metrics", "tokens", "-O", "json", "--no-ignore", "--no-skip-generated", "."],
            cwd=scratch, capture_output=True, text=True, check=True,
        )
    by_copy = {}
    for line in run.stdout.splitlines():
        record = json.loads(line)
        by_copy[record["name"].removeprefix("./")] = record["metrics"]["tokens"]["tokens"]
    missing = [name for name, copy in names.items() if copy not in by_copy]
    if missing:
        raise SystemExit(f"bca gave no count for {missing}")
    return {name: by_copy[copy] for name, copy in names.items()}


def measure(root: pathlib.Path) -> dict[str, tuple[str, int]]:
    """Each counted file, with its kind (code or other) and its tokens."""
    names = [name for name in tracked_files(root) if pathlib.PurePosixPath(name).suffix not in DOCUMENT_SUFFIXES]
    by_bca = bca_tokens(root, {name: bca_name(name) for name in names if bca_name(name)})
    readings = {}
    for name in names:
        suffix = pathlib.PurePosixPath(name).suffix
        kind = "code" if suffix in CODE_SUFFIXES else "other"
        if name in by_bca:
            tokens = by_bca[name]
        else:
            tokens = lexical_tokens((root / name).read_text(), suffix)
        readings[name] = (kind, tokens)
    return readings


def measure_commit(root: pathlib.Path, revision: str) -> dict[str, tuple[str, int]]:
    with tempfile.TemporaryDirectory() as scratch:
        subprocess.run(["git", "-C", str(root), "worktree", "add", "--detach", scratch, revision],
                       capture_output=True, check=True)
        try:
            return measure(pathlib.Path(scratch))
        finally:
            subprocess.run(["git", "-C", str(root), "worktree", "remove", "--force", scratch],
                           capture_output=True, check=True)


def totals(readings: dict[str, tuple[str, int]]) -> dict[str, int]:
    sums = {"code": 0, "other": 0}
    for kind, tokens in readings.values():
        sums[kind] += tokens
    return sums


def main() -> None:
    parser = argparse.ArgumentParser(description="The scale budget gate.")
    parser.add_argument("--base", help="the commit to compare with")
    parser.add_argument("--summary", default="budget-summary.tsv")
    options = parser.parse_args()

    root = pathlib.Path(__file__).resolve().parent.parent
    caps = tomllib.loads((root / "budget.toml").read_text())["cap"]
    limits = {"code": caps["code_tokens"], "other": caps["other_tokens"]}
    new = measure(root)
    old = measure_commit(root, options.base) if options.base else {}
    new_totals, old_totals = totals(new), totals(old)

    rows = [("scope", "key", "old", "new", "delta", "limit")]
    for kind in ("code", "other"):
        before = old_totals[kind] if options.base else ""
        delta = f"{new_totals[kind] - old_totals[kind]:+d}" if options.base else ""
        rows.append(("total", f"{kind}_tokens", before, new_totals[kind], delta, limits[kind]))
    for name in sorted(set(new) | set(old)):
        kind, after = new.get(name, (old.get(name, ("", 0))[0], 0))
        before = old.get(name, (kind, 0))[1] if options.base else ""
        if options.base and before == after:
            continue
        delta = f"{after - before:+d}" if options.base else ""
        rows.append((f"file:{kind}", name, before, after, delta, ""))
    text = "\n".join("\t".join(str(cell) for cell in row) for row in rows) + "\n"
    pathlib.Path(options.summary).write_text(text)
    sys.stdout.write(text)

    over = [kind for kind in limits if new_totals[kind] > limits[kind]]
    for kind in over:
        print(f"over budget: {kind}_tokens is {new_totals[kind]}, over {limits[kind]}", file=sys.stderr)
    sys.exit(1 if over else 0)


if __name__ == "__main__":
    main()
