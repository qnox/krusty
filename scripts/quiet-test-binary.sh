#!/usr/bin/env bash
# Run one libtest binary as a timed phase whose log shows progress, not every passing test.
#
# Source after scripts/test-deadline.sh and scripts/phase-timing.sh. run_test_binary captures the
# binary's whole output in a log. While it runs, it prints `<prefix>: <phase> <done>/<total> tests
# in <s>s` every KRUSTY_TEST_PROGRESS_SECONDS (default 60): `total` is what libtest announced in
# its `running N tests` lines, `done` the result lines it has written so far. When the binary
# fails or times out, the log is replayed to stderr in full except its `test … ... ok` lines, so
# every failure, panic, captured output, timeout banner and the final summary still print.
#
#   run_test_binary <phase name> <timeout seconds> <binary> [libtest arguments...]
#
# It returns the binary's status (124 on timeout) and never exits the calling shell.

# The log's announced test count and finished result lines, as `done/total`.
test_binary_progress() {
  awk '
    /^running [0-9]+ tests?$/ { total += $2 }
    /^test .* \.\.\. (ok|FAILED|ignored)/ { done++ }
    END { printf "%d/%d", done, total }
  ' "$1"
}

# The log without its passing-test lines.
test_binary_replay() {
  grep -v -E '^test .* \.\.\. ok$' "$1" || true
}

run_test_binary() {
  local name="$1" seconds="$2" log pid status=0
  local interval="${KRUSTY_TEST_PROGRESS_SECONDS:-60}" started=$SECONDS next
  shift 2
  log="$(mktemp)"
  phase_begin "$name"
  run_with_deadline "$seconds" "$@" >"$log" 2>&1 &
  pid=$!
  next=$((started + interval))
  while kill -0 "$pid" 2>/dev/null; do
    sleep 1
    if [ "$SECONDS" -ge "$next" ] && kill -0 "$pid" 2>/dev/null; then
      echo "${phase_log_prefix}: ${name} $(test_binary_progress "$log") tests in $((SECONDS - started))s" >&2
      next=$((next + interval))
    fi
  done
  wait "$pid" || status=$?
  echo "${phase_log_prefix}: ${name} $(test_binary_progress "$log") tests" >&2
  phase_end "$name"
  if [ "$status" -ne 0 ]; then
    [ "$status" -ne 124 ] || echo "${phase_log_prefix}: TIMEOUT after ${seconds}s" >>"$log"
    echo "${phase_log_prefix}: $1 exited with status $status" >&2
    test_binary_replay "$log" >&2
  fi
  rm -f "$log"
  return "$status"
}
