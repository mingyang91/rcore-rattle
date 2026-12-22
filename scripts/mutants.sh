#!/usr/bin/env bash
# Each mutant must fail verification at the goal it names.
#
# Usage: scripts/mutants.sh [--shard I/N] [mutants/NAME.tsv ...]
#
# With --shard, only every Nth mutant runs, from the Ith on (I from 1 to N), so the N shards run each
# mutant once. The lines of the mutants that failed as they must go to target/mutants-killed.tsv.
#
# A line of a mutants file is: a file of the kernel crate (kernel/...), a sed expression (GNU sed),
# the goal that must fail, and what the mutant breaks, separated by tabs. A goal is named as in
# proofs/: a function and its goal, such as `space-mmap-returns-clause-mapped`, which the build
# reports as not proved; or an answer in proofs/Lib.antt, a loop invariant in proofs/Invariants.antt
# or a lemma in specs/, which the build reports as no longer checking. The script applies each
# mutant to the file, builds the kernel with Bazel, and restores the file. It fails if a mutant does
# not change the file, if the build of a mutant passes, if the named goal is not among those that
# fail, or if a declaration that the mutant changed in specs/ or proofs/ is among them: then the
# mutant itself does not check, which says nothing about the proofs. A mutant of a .rt file needs no
# such check: Rattle type checks the sources before it reads specs/ or proofs/ (`theorem` in upstream's
# compiler/cli/rattle/src/proofs.rt), so a type error is never reported at a goal.
set -euo pipefail
cd "$(dirname "$0")/.."

shard=1 shards=1
if [ "${1:-}" = --shard ]; then
  [[ "${2:-}" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || { echo "--shard needs I/N" >&2; exit 2; }
  shard=${BASH_REMATCH[1]} shards=${BASH_REMATCH[2]}
  [ "$shard" -le "$shards" ] || { echo "there is no shard $shard of $shards" >&2; exit 2; }
  shift 2
fi
files=("$@")
[ ${#files[@]} -gt 0 ] || files=(mutants/*.tsv)

saved=""
log=$(mktemp)
restore() { if [ -n "$saved" ]; then cp "$saved.orig" "$saved"; rm -f "$saved.orig"; saved=""; fi; }
trap 'restore; rm -f "$log"' EXIT

# The declaration in proofs/ or specs/ that encloses line $2 of file $1.
declaration() {
  awk -v n="$2" 'NR <= n && /^ *((unfoldable|abbrev) )?pub / { l = $0 } END { sub(/^ *((unfoldable|abbrev) )?pub (data |record )?/, "", l); sub(/ .*/, "", l); print l }' "$1"
}

# Every goal that the build log names as not proved, and every declaration of proofs/ or specs/ that fails.
failing() {
  awk '/^error: `[^`]*` has goals/ { split($0, a, "`"); fn = a[2] }
       /^    goal / { g = $2; sub(/,$/, "", g); print fn "-" g }' "$log"
  { grep -o -- '--> kernel/\(proofs\|specs\)/[A-Za-z]*\.antt:[0-9]*' "$log" || true; } | while read -r _ at; do
    declaration "${at%%:*}" "${at##*:}"
  done
}

# The declarations of the AnTT file $1 that the mutant changed.
changed() {
  [ "${1##*.}" = antt ] || return 0
  { diff "$1.orig" "$1" || true; } | sed -n 's/^[0-9,]*[acd]\([0-9]*\).*/\1/p' | while read -r at; do declaration "$1" "$at"; done
}

killed=target/mutants-killed.tsv
mkdir -p target
: > "$killed"
survivors=0
seen=0
for list in "${files[@]}"; do
  while IFS=$'\t' read -r file expression goal breaks; do
    [ -n "$file" ] && [ "${file:0:1}" != "#" ] || continue
    seen=$((seen + 1))
    [ $((seen % shards)) -eq $((shard % shards)) ] || continue
    cp "$file" "$file.orig"
    saved=$file
    sed -i -e "$expression" "$file"
    if cmp -s "$file" "$file.orig"; then
      echo "not applied: $file: $expression" >&2
      survivors=$((survivors + 1))
    elif bazel build //kernel > "$log" 2>&1; then
      echo "SURVIVED: $breaks ($file: $expression)" >&2
      survivors=$((survivors + 1))
    elif failed=$(failing | sort -u); ! grep -qxF -- "$goal" <<< "$failed"; then
      echo "WRONG GOAL: $breaks: $goal did not fail; failed: $(tr '\n' ' ' <<< "$failed")" >&2
      survivors=$((survivors + 1))
    elif broken=$(changed "$file" | sort -u | grep -xF -- "$failed"); then
      echo "BROKEN MUTANT: $breaks: its own declaration does not check: $broken" >&2
      survivors=$((survivors + 1))
    else
      echo "killed at $goal: $breaks"
      printf '%s\t%s\t%s\t%s\n' "$file" "$expression" "$goal" "$breaks" >> "$killed"
    fi
    restore
  done < "$list"
done
echo "shard $shard/$shards: $(wc -l < "$killed") killed, $survivors not, of $seen mutants in all shards"
exit $((survivors > 0))
