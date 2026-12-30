#!/usr/bin/env bash
# Run a Gradle or Maven build and, when it fails, report its compile errors as SARIF.
#
#   scripts/run-jvm-build.sh <name> <command> [arguments...]
#
# The command's output passes through and its exit status is this script's. With
# KRUSTY_TEST_REPORTS=<directory>, `errorformat` turns the errors kotlinc and javac printed into
# `<directory>/<name>.sarif`: neither compiler has a documented structured output of its own.
set -uo pipefail

name="$1"
shift
[ -n "${KRUSTY_TEST_REPORTS:-}" ] || exec "$@"
output="$(mktemp)"
errors="$(mktemp)"
trap 'rm -f "$output" "$errors"' EXIT
"$@" 2>&1 | tee "$output"
status=${PIPESTATUS[0]}
[ "$status" -ne 0 ] || exit 0

# kotlinc under Gradle, javac under Gradle, and either compiler under Maven.
grep -E '^e: file://|^/[^:]+\.java:[0-9]+: error: |^\[ERROR\] /[^:]+:\[[0-9]+,[0-9]+\] ' "$output" |
  sort -u >"$errors"
if [ ! -s "$errors" ]; then
  exit "$status"
elif ! command -v errorformat >/dev/null 2>&1; then
  echo "run-jvm-build: no SARIF report of $name: errorformat is not installed" >&2
else
  mkdir -p "$KRUSTY_TEST_REPORTS"
  errorformat -w=sarif -sarif.tool-name="$name" \
    '%t: file://%f:%l:%c %m' '%f:%l: %trror: %m' '[%tRROR] %f:[%l\,%c] %m' \
    <"$errors" >"$KRUSTY_TEST_REPORTS/$name.sarif" ||
    echo "run-jvm-build: errorformat could not convert the errors of $name" >&2
fi
exit "$status"
