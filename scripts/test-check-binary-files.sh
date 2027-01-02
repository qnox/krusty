#!/usr/bin/env bash
# Exercise scripts/check-binary-files.sh in a fixture Git checkout, one verdict per case.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

while IFS= read -r variable; do
  unset "$variable"
done < <(git rev-parse --local-env-vars)

repo=$(cd "$(dirname "$0")/.." && pwd)
tree=$(mktemp -d)
trap 'rm -rf "$tree"' EXIT
mkdir -p "$tree/scripts"
cp "$repo/scripts/check-binary-files.sh" "$tree/scripts/"
git init -q "$tree"
printf 'text\n' > "$tree/readme.md"
: > "$tree/placeholder.jar"
printf '# allowed\n' > "$tree/scripts/binary-files.allowlist"
git -C "$tree" add -A

run() { (cd "$tree" && scripts/check-binary-files.sh 2>&1); }

run >/dev/null || { echo "text and empty files must pass" >&2; exit 1; }

printf 'PK\0\3\4' > "$tree/blob.klib"
git -C "$tree" add -A
if out=$(run); then echo "an unlisted binary must fail" >&2; exit 1; fi
grep -q 'blob.klib' <<<"$out" || { echo "the failure must name the file: $out" >&2; exit 1; }

printf 'blob.klib  # test input\n' >> "$tree/scripts/binary-files.allowlist"
run >/dev/null || { echo "a listed binary must pass" >&2; exit 1; }

git -C "$tree" rm -qf blob.klib
if out=$(run); then echo "a stale entry must fail" >&2; exit 1; fi
grep -q 'blob.klib' <<<"$out" || { echo "the failure must name the entry: $out" >&2; exit 1; }
echo ok
