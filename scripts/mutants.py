#!/usr/bin/env python3
"""Prove the kernel, fs and log, then check that each mutant fails verification at the goal it names.

Usage: python3 -I scripts/mutants.py [--cold | --proof-elsewhere] [--jobs N] [--memory-mb N] [--part I/N] [mutants/NAME.tsv ...]
       python3 -I scripts/mutants.py --target LABEL TABLE...

A line of a mutants file is: a file of a crate (kernel/..., fs/... or log/...), a sed expression (GNU sed), the goal that
must fail, and what the mutant breaks, separated by tabs, none of them empty. A goal is named as in proofs/: a
function and its goal, such as `space-mmap-returns-clause-mapped`, which Rattle reports as not proved; or an
answer in proofs/Lib.antt, a loop invariant in proofs/Invariants.antt or a lemma in specs/, which Rattle reports
as no longer checking. Without a file, every mutant of mutants/ runs. --part 1/10 to --part 10/10 split them between
ten machines.

The real proof is `bazel build //kernel`, which proves fs and log too. It starts from an empty cache of AnTT and never reads
the ones below; Bazel skips it if nothing that it reads has changed since it last passed. Beside it, the script fills
a cache for each crate with the command of `bazel run //kernel:kernel.dev`, or that of fs or log. Each mutant then gets its own
copy of its crate's sources and cache, and the same command checks that crate, so AnTT rechecks only what the mutant
reaches. With --cold a mutant gets no cache. That takes far longer; use it to compare the two after a change of the toolchain.

With --proof-elsewhere the script leaves out the real proof, so its verdicts count only if `bazel build //kernel` passes
on the same commit in another job, as in .github/workflows/mutants.yml. Filling the caches still shows that the sources
without a mutant pass the command that checks the mutants.

With --target, `bazel build LABEL` checks each mutant, in this checkout and one after another: a target above the
kernel reads what the kernel's own steps write, so a trial of that target alone would not see a mutant of the kernel.
Such a table is for mistakes that the kernel's own proof does not see, so a mutant with which a declaration of
kernel/ fails is not killed (KERNEL FAILS). Each file is put back after its mutant, also when the script is
interrupted or terminated. Nothing can put it back after a SIGKILL: then look at `git diff`.
sail/mutants.tsv is for //sail/whole:sail_whole.

A mutant is killed if the check fails and the goal it names is among those that fail. The script fails unless
it kills every mutant. The other verdicts are:
  not applied     the mutant does not change its file
  SURVIVED        the check passes
  WRONG GOAL      the named goal is not among those that fail
  BROKEN MUTANT   a declaration that the mutant changed in specs/ or proofs/ is among them: then the mutant
                  itself does not check, which says nothing about the proofs
A mutant of a .rt file needs no such check: Rattle type checks the sources before it reads specs/ or proofs/
(`theorem` in upstream's compiler/cli/rattle/src/proofs.rt), so a type error is never reported at a goal.

target/mutants.tsv gets a line for each mutant, in the order of the tables: the verdict, the file, the goal,
what it breaks, and every goal that failed. It has no times, so `diff` compares two runs. Every run deletes the
file of the run before, with or without --cold, so save a copy of it before the run to compare it with.
"""

import argparse
import hashlib
import os
import pathlib
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATES = ("fs", "log", "kernel")
CORES = len(os.sched_getaffinity(0))
# A mutant takes up to 830 MB on one thread (measured on 2026-12-22).
MUTANT_BYTES = 900 << 20
# As Bazel runs the compiler (MALLOC_TUNING in upstream's bazel/malloc.bzl).
ENVIRONMENT = {
    "PATH": "/usr/bin:/bin",
    "LC_ALL": "C.UTF-8",
    "GLIBC_TUNABLES": "glibc.malloc.top_pad=67108864:glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=1000",
}
DECLARATION = re.compile(r" *(?:(?:unfoldable|abbrev) )?pub (?:data |record )?([^ ]*)")


def available() -> int:
    return int(re.search(r"MemAvailable: *(\d+)", pathlib.Path("/proc/meminfo").read_text())[1]) << 10


class Checker:
    """Runs `rattle` on copies of the crates, and stops every run once they take more memory than the cap."""

    def __init__(self, work: pathlib.Path, cap: int):
        self.work, self.cap = work, cap
        self.arguments = {}
        for crate in CRATES:
            script = (ROOT / f"bazel-bin/{crate}/{crate}.dev").read_text()
            command = next(line for line in script.split("\n") if " theorem " in line)
            self.arguments[crate] = shlex.split(command[command.index("'--trial'"):])
            shutil.copytree(ROOT / crate, work / crate)
        self.running: set[subprocess.Popen] = set()
        self.peak = 0
        threading.Thread(target=self.watch, daemon=True).start()

    def watch(self) -> None:
        while True:
            total = 0
            for process in list(self.running):
                try:
                    total += int(pathlib.Path(f"/proc/{process.pid}/statm").read_text().split()[1]) * os.sysconf("SC_PAGE_SIZE")
                except (OSError, IndexError):
                    pass  # it has just ended
            self.peak = max(self.peak, total)
            if self.peak > self.cap:
                for process in list(self.running):
                    process.kill()
            time.sleep(0.1)

    def lay(self, top: pathlib.Path, crate: str) -> pathlib.Path:
        """A copy of the crate's sources, beside links to what the command names as ../NAME, and to the interfaces of the
        crates that it uses."""
        folder = top / "_main"
        shutil.copytree(self.work / crate, folder / crate)
        runfiles = (ROOT / f"bazel-bin/{crate}/{crate}.dev.runfiles").resolve()
        for entry in [*runfiles.iterdir(), *(runfiles / "_main").iterdir()]:
            link = top / entry.relative_to(runfiles)
            if not link.exists():
                link.symlink_to(entry)
        return folder

    def trial(self, folder: pathlib.Path, crate: str, threads: int) -> tuple[int, str]:
        """The exit code and the output of one check. AnTT's cache is in the folder's state/."""
        (folder / "state").mkdir(exist_ok=True)
        command = ["../rattle+/rattle", "theorem", "--threads", str(threads), "--untracked", "--output", "state/theorem"]
        with tempfile.TemporaryFile(dir=self.work) as log:
            if self.peak <= self.cap:
                process = subprocess.Popen(command + self.arguments[crate], cwd=folder, env=ENVIRONMENT,
                                           stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
                self.running.add(process)
                process.wait()
                self.running.remove(process)
            if self.peak > self.cap:
                raise SystemExit(f"stopped: rattle took {self.peak >> 20} MB, over the cap of {self.cap >> 20} MB")
            log.seek(0)
            return process.returncode, log.read().decode(errors="replace")

    def warm(self, crate: str) -> pathlib.Path:
        """Fills a cache with the crate's own check.

        AnTT keeps a module's records by declaration only once it checks the module again (`keeps_records` in
        upstream's compiler/antt-facade/src/check.rs). A comment at the end of each file has it do so and
        changes no declaration. The last pass is over the real files again.
        """
        folder = self.lay(self.work / f"warm-{crate}", crate)
        for comment in ("", "\n-- again\n", ""):
            for path in (self.work / crate).rglob("*.antt"):
                (folder / path.relative_to(self.work)).write_text(path.read_text() + comment)
            code, log = self.trial(folder, crate, CORES)
            if code != 0:
                raise SystemExit(f"{crate} itself fails:\n{log}")
        for path in (folder / "state").rglob("*"):
            if path.is_file():
                path.chmod(0o444)
        return folder / "state"

    def check(self, mutant: list[str], caches: dict[str, pathlib.Path]) -> tuple[str, set[str]]:
        """The verdict on a mutant, and every goal that failed."""
        file, expression, _, _ = mutant
        crate = file.split("/")[0]
        with tempfile.TemporaryDirectory(dir=self.work) as top:
            folder = self.lay(pathlib.Path(top), crate)
            subprocess.run(["sed", "-i", "-e", expression, folder / file], check=True)
            changed = changed_declarations(self.work / file, folder / file)
            if changed is None:
                print(f"not applied: {file}: {expression}", flush=True)
                return "not applied", set()
            if caches:
                # Links, not copies: AnTT writes a new file and renames it, so it never changes a shared one.
                shutil.copytree(caches[crate], folder / "state", copy_function=os.link)
            began = time.monotonic()
            code, log = self.trial(folder, crate, 1)
            failed = failing(log, folder)
        return judge(mutant, code, log, failed, changed, began)


def judge(mutant: list[str], code: int, log: str, failed: set[str], changed: set[str], began: float) -> tuple[str, set[str]]:
    """The verdict on a mutant whose check gave this exit code and log, and every goal that failed."""
    _, _, goal, breaks = mutant
    if code == 0:
        verdict = "SURVIVED"
    elif goal not in failed:
        verdict = "WRONG GOAL"
    elif changed & failed:
        verdict = "BROKEN MUTANT"
    else:
        verdict = "killed"
    if verdict == "killed":
        others = ""
    elif any(failed):
        others = f"; failed: {' '.join(sorted(failed))}"
    else:
        end = "\n".join(log.rstrip().split("\n")[-10:])
        others = f"; no goal failed; exit code {code}; the end of the log:\n{end or '(it is empty)'}"
    print(f"{verdict} at {goal}: {breaks} ({time.monotonic() - began:.1f} s){others}", flush=True)
    return verdict, failed


def check_by_build(target: str, mutant: list[str]) -> tuple[str, set[str]]:
    """The verdict on a mutant of this checkout, by Bazel, and every goal that failed."""
    file, expression, _, _ = mutant
    path = ROOT / file
    with tempfile.TemporaryDirectory() as folder:
        kept = pathlib.Path(folder, path.name)
        shutil.copy2(path, kept)
        try:
            subprocess.run(["sed", "-i", "-e", expression, path], check=True)
            changed = changed_declarations(kept, path)
            if changed is None:
                print(f"not applied: {file}: {expression}", flush=True)
                return "not applied", set()
            began = time.monotonic()
            built = subprocess.run(["bazel", "build", target], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            log = built.stdout.decode(errors="replace")
            failed = failing(log, ROOT)
            if "--> kernel/" in log:
                print(f"KERNEL FAILS: {mutant[3]}; failed: {' '.join(sorted(failed))}", flush=True)
                return "KERNEL FAILS", failed
            return judge(mutant, built.returncode, log, failed, changed, began)
        finally:
            shutil.copy2(kept, path)


def declaration(lines: list[str], number: int) -> str:
    """The declaration of an AnTT file that encloses the line of this number."""
    return next((found[1] for line in reversed(lines[:number]) if (found := DECLARATION.match(line))), "")


def changed_declarations(old: pathlib.Path, new: pathlib.Path) -> set[str] | None:
    """The declarations of an AnTT file that differ; none for another file, and None if the files are the same."""
    difference = subprocess.run(["diff", old, new], capture_output=True, text=True)
    if difference.returncode == 0:
        return None
    if new.suffix != ".antt":
        return set()
    lines = new.read_text().split("\n")
    ranges = re.findall(r"^[0-9,]*[acd]([0-9]+),?([0-9]*)", difference.stdout, re.M)
    return {declaration(lines, at) for first, last in ranges for at in range(int(first), int(last or first) + 1)}


def failing(log: str, folder: pathlib.Path) -> set[str]:
    """Every goal that is not proved, and every declaration of proofs/ or specs/ that does not check."""
    found, function = set(), ""
    for line in log.split("\n"):
        if header := re.match(r"error: `([^`]*)` has goals", line):
            function = header[1]
        elif goal := re.match(r"    goal +([^ ]+?),?(?: |$)", line):
            found.add(f"{function}-{goal[1]}")
    for path, at in re.findall(r"--> ((?:kernel|fs|log|sail/[a-z]+)/(?:proofs|specs)/[A-Za-z]*\.antt):([0-9]+)", log):
        found.add(declaration((folder / path).read_text().split("\n"), int(at)))
    return found


def digest(folder: pathlib.Path) -> str:
    total = hashlib.sha256()
    for path in sorted(folder.rglob("*")):
        if path.is_file():
            total.update(f"{path} {hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
    return total.hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description="Check that every mutant fails at the goal it names.")
    proof = parser.add_mutually_exclusive_group()
    proof.add_argument("--cold", action="store_true", help="check each mutant from an empty cache")
    proof.add_argument("--proof-elsewhere", action="store_true", help="leave `bazel build //kernel` to another job on the same commit")
    parser.add_argument("--jobs", type=int, default=16, help="mutants at once; fewer if the cores or the memory are")
    parser.add_argument("--memory-mb", type=int, help="the cap; by default three quarters of the available memory")
    parser.add_argument("--part", default="1/1", help="I/N: check only each Nth mutant, from the Ith on")
    parser.add_argument("--target", help="build this target for each mutant, in this checkout")
    parser.add_argument("tables", nargs="*", type=pathlib.Path)
    options = parser.parse_args()

    report = ROOT / "target/mutants.tsv"
    report.unlink(missing_ok=True)
    mutants = []
    for table in options.tables or sorted((ROOT / "mutants").glob("*.tsv")):
        lines = [line for line in table.read_text().split("\n") if line and line[0] != "#"]
        mutants += [line.split("\t") for line in lines]
    if not mutants or any(len(mutant) != 4 or not all(mutant) for mutant in mutants):
        raise SystemExit("a table has no mutants, or a line without four fields that all have text")
    part, parts = map(int, options.part.split("/"))
    if not 1 <= part <= parts:
        raise SystemExit(f"there is no part {options.part}")
    mutants = mutants[part - 1::parts]

    if options.target:
        if not options.tables:
            raise SystemExit("--target needs a table: those of mutants/ are for the kernel's own trial")
        # So that `finally` puts a mutant's file back.
        signal.signal(signal.SIGTERM, lambda *_: sys.exit("terminated"))
        subprocess.run(["bazel", "build", options.target], cwd=ROOT, check=True)
        results = [check_by_build(options.target, mutant) for mutant in mutants]
        killed = sum(verdict == "killed" for verdict, _ in results)
        print(f"{killed} killed of {len(mutants)} mutants")
        sys.exit(killed != len(mutants))

    cap = options.memory_mb << 20 if options.memory_mb else available() * 3 // 4
    jobs = max(1, min(options.jobs, CORES, cap // MUTANT_BYTES))
    subprocess.run(["bazel", "build", *(f"//{crate}:{crate}.dev" for crate in CRATES)], cwd=ROOT, check=True)
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="mutants-") as work:
        began = time.monotonic()
        checker = Checker(pathlib.Path(work), cap)
        print(f"{len(mutants)} mutants, {jobs} at once on {CORES} cores, at most {cap >> 20} MB", flush=True)
        if options.proof_elsewhere:
            print("not proved here: these verdicts count only if `bazel build //kernel` passes on this commit elsewhere", flush=True)
        with nullcontext() if options.proof_elsewhere else subprocess.Popen(["bazel", "build", "//kernel"], cwd=ROOT) as proof:
            caches = {} if options.cold else {crate: checker.warm(crate) for crate in CRATES}
        if proof and proof.returncode != 0:
            raise SystemExit("the kernel, fs or log is not proved")
        proved = time.monotonic()
        before = [digest(cache) for cache in caches.values()]
        with ThreadPoolExecutor(jobs) as pool:
            results = list(pool.map(lambda mutant: checker.check(mutant, caches), mutants))
        if [digest(cache) for cache in caches.values()] != before:
            raise SystemExit("a mutant changed a cache that all of them share, so no verdict counts")
        ended = time.monotonic()

    with open(report, "w") as lines:
        for (file, _, goal, breaks), (verdict, failed) in zip(mutants, results, strict=True):
            print(verdict, file, goal, breaks, " ".join(sorted(failed)), sep="\t", file=lines)
    killed = sum(verdict == "killed" for verdict, _ in results)
    print(f"{killed} killed of {len(mutants)} mutants; {ended - began:.0f} s, of which {proved - began:.0f} s before "
          f"the first; rattle took up to {checker.peak >> 20} MB on the caches and the mutants")
    sys.exit(killed != len(mutants))


if __name__ == "__main__":
    main()
