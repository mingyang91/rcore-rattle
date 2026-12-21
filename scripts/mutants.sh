#!/usr/bin/env bash
# Each mutant must fail verification. Usage: scripts/mutants.sh [mutants/NAME.tsv ...]
#
# A line of a mutants file is: a file of a Rattle crate (kernel/... or probes/<crate>/...), a sed
# expression (GNU sed), and what the mutant breaks, separated by tabs. The script applies each
# mutant to the file, builds the crate with Bazel, and restores the file. It fails if a mutant does not change the file or if the
# build of a mutant passes.
set -euo pipefail
cd "$(dirname "$0")/.."

files=("$@")
[ ${#files[@]} -gt 0 ] || files=(mutants/*.tsv)

saved=""
restore() { if [ -n "$saved" ]; then cp "$saved.orig" "$saved"; rm -f "$saved.orig"; saved=""; fi; }
trap restore EXIT

survivors=0
for list in "${files[@]}"; do
  while IFS=$'\t' read -r file expression breaks; do
    [ -n "$file" ] && [ "${file:0:1}" != "#" ] || continue
    case "$file" in
      probes/*) package=$(cut -d/ -f1-2 <<< "$file") ;;
      *) package=$(cut -d/ -f1 <<< "$file") ;;
    esac
    cp "$file" "$file.orig"
    saved=$file
    sed -i -e "$expression" "$file"
    if cmp -s "$file" "$file.orig"; then
      echo "not applied: $file: $expression" >&2
      survivors=$((survivors + 1))
    elif bazel build "//$package" > /dev/null 2>&1; then
      echo "SURVIVED: $breaks ($file: $expression)" >&2
      survivors=$((survivors + 1))
    else
      echo "killed: $breaks"
    fi
    restore
  done < "$list"
done
exit $((survivors > 0))
