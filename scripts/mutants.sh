#!/usr/bin/env bash
# Each mutant must fail verification at the goal it names. Usage: scripts/mutants.sh [mutants/NAME.tsv ...]
#
# A line of a mutants file is: a file of the kernel crate (kernel/...), a sed expression (GNU sed),
# the goal that must fail, and what the mutant breaks, separated by tabs. A goal is named as in
# proofs/: a function and its goal, such as `space-mmap-returns-clause-mapped`, which the build
# reports as not proved; or an answer in proofs/Lib.antt or a loop invariant in
# proofs/Invariants.antt, which the build reports as no longer checking. The script applies each
# mutant to the file, builds the kernel with Bazel, and restores the file. It fails if a mutant does
# not change the file, if the build of a mutant passes, or if the named goal is not among those
# that fail.
set -euo pipefail
cd "$(dirname "$0")/.."

files=("$@")
[ ${#files[@]} -gt 0 ] || files=(mutants/*.tsv)

saved=""
log=$(mktemp)
restore() { if [ -n "$saved" ]; then cp "$saved.orig" "$saved"; rm -f "$saved.orig"; saved=""; fi; }
trap 'restore; rm -f "$log"' EXIT

# The declaration in proofs/ that encloses line $2 of file $1.
declaration() {
  awk -v n="$2" 'NR <= n && /^(abbrev )?pub / { l = $0 } END { sub(/^(abbrev )?pub /, "", l); sub(/ .*/, "", l); print l }' "$1"
}

# Every goal that the build log names as not proved, and every declaration of proofs/ that fails.
failing() {
  awk '/^error: `[^`]*` has goals/ { split($0, a, "`"); fn = a[2] }
       /^    goal / { g = $2; sub(/,$/, "", g); print fn "-" g }' "$log"
  { grep -o -- '--> kernel/proofs/[A-Za-z]*\.antt:[0-9]*' "$log" || true; } | while read -r _ at; do
    declaration "${at%%:*}" "${at##*:}"
  done
}

survivors=0
for list in "${files[@]}"; do
  while IFS=$'\t' read -r file expression goal breaks; do
    [ -n "$file" ] && [ "${file:0:1}" != "#" ] || continue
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
    else
      echo "killed at $goal: $breaks"
    fi
    restore
  done < "$list"
done
exit $((survivors > 0))
