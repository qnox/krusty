#!/usr/bin/env bash
# Exercise scripts/require-checks.sh: a job's summary of its own checks fails on a failed check, and
# on one that was cancelled or skipped unless the run itself was cancelled.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/require-checks.sh"
failures=0
expect() { # <expected exit> <run cancelled> <checks...>
  local want="$1" cancelled="$2"
  shift 2
  local got=0
  RUN_CANCELLED="$cancelled" bash "$script" "$@" >/dev/null || got=$?
  [ "$got" = "$want" ] || { echo "FAIL: cancelled=$cancelled $* exited $got, expected $want" >&2; failures=$((failures + 1)); }
}
expect 0 false "a=success" "b=success"
expect 1 false "a=success" "b=failure"
expect 1 false "a=success" "b=cancelled"
expect 1 false "a=success" "b=skipped"
expect 1 false "a=success" "b="
# A cancelled run: what it cancelled or skipped is no failure of the job, a real failure still is.
expect 0 true "a=success" "b=cancelled" "c=skipped"
expect 1 true "a=failure" "b=cancelled"
expect 1 true "a=success" "b="
# The names and outcomes are printed as before.
out=$(RUN_CANCELLED=false bash "$script" "Bazel 9.3.1=success" "build-tools=failure" || true)
[ "$out" = $'Bazel 9.3.1: success\nbuild-tools: failure' ] || { echo "FAIL: printed '$out'" >&2; failures=$((failures + 1)); }
if [ "$failures" -ne 0 ]; then
  echo "$failures require-checks test(s) failed" >&2
  exit 1
fi
echo "require-checks tests passed"
