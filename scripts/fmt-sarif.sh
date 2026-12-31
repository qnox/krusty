#!/usr/bin/env bash
# Pass rustfmt's `--check` output through unchanged and, when reports are asked for, add each file
# it would reformat to fmt-check.sarif (scripts/report-sarif.sh), at the line of its "Diff in".
#
#   cargo fmt --all --check | scripts/fmt-sarif.sh
#
# It never fails: the caller's pipefail keeps rustfmt's own exit status.
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
while IFS= read -r line || [ -n "$line" ]; do
  printf '%s\n' "$line"
  if [[ -n ${KRUSTY_TEST_REPORTS:-} && $line =~ ^Diff\ in\ (.+):([0-9]+):$ ]]; then
    file="${BASH_REMATCH[1]#"$root"/}" at="${BASH_REMATCH[2]}"
    bash "$here/report-sarif.sh" fmt-check "$file:$at is not formatted as rustfmt formats it; run 'just fmt'" "$file" "$at" || true
  fi
done
exit 0
