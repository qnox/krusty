#!/usr/bin/env bash
# Exercise scripts/smoke-lint.sh: each lint job reports as soon as it ends, so a run that dies in a
# later step has already said which checks passed.
set -euo pipefail

source_scripts="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT

failures=0
fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}

# A stand-in for smoke.sh: starts a passing and a failing job, then, without waiting for them
# through finish_lint, records what has been reported.
cat >"$fixture/run.sh" <<'RUN'
set -euo pipefail
source "$1/smoke-lint.sh"
step() { printf 'smoke: %s\n' "$*" >&2; }
merge_dir="$2"
lint_logs="$2/logs"
mkdir -p "$lint_logs"
lint_job "passing check" true
lint_job "failing check" bash -c 'echo the reason; exit 3'
for _ in $(seq 100); do
  [ "$(grep -cE '(ok|FAILED):' "$2/report")" -lt 2 ] || break
  sleep 0.1
done
cp "$2/report" "$2/before-finish"
finish_lint
echo "not reached"
RUN

status=0
bash "$fixture/run.sh" "$source_scripts" "$fixture" >"$fixture/out" 2>"$fixture/report" || status=$?

grep -qx 'smoke: ok: passing check' "$fixture/before-finish" || fail "a passing job reports when it ends"
grep -qx 'smoke: FAILED: failing check' "$fixture/before-finish" || fail "a failing job reports when it ends"
[ "$status" = 1 ] || fail "a failed job fails the run: status $status"
grep -qx 'the reason' "$fixture/report" || fail "a failed job's log is printed"
[ "$(grep -c 'ok: passing check' "$fixture/report")" = 1 ] || fail "a result is reported once"
[ ! -s "$fixture/out" ] || fail "nothing runs after a failed check: $(cat "$fixture/out")"

[ "$failures" -eq 0 ] || exit 1
echo "smoke lint tests passed"
