#!/usr/bin/env bash
# Run one libtest binary as a timed phase whose log shows progress, not every passing test.
#
# Source after scripts/test-deadline.sh and scripts/phase-timing.sh. run_test_binary captures the
# binary's whole output in a log. While it runs, it prints `<prefix>: <phase> <done>/<total> tests
# in <s>s` every KRUSTY_TEST_PROGRESS_SECONDS (default 60): `total` is what libtest announced in
# its `running N tests` lines, `done` the result lines it has written so far, followed by the test
# process's resident memory when it can be read. When the binary
# fails or times out, the log is replayed to stderr in full except its `test … ... ok` lines, so
# every failure, panic, captured output, timeout banner and the final summary still print.
#
#   run_test_binary <phase name> <timeout seconds> <binary> [libtest arguments...]
#
# With KRUSTY_TEST_REPORT_TIME=1 the binary also reports each test's duration (`test x ... ok <1.2s>`,
# libtest's unstable --report-time, which RUSTC_BOOTSTRAP=1 enables for the run), and the phase
# prints its KRUSTY_TEST_SLOWEST (default 20) slowest tests. A timeout's replay names the tests
# still running through libtest's own `has been running for over 60 seconds` lines.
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

# The resident memory in MiB of the largest running process whose executable is `$1`, or nothing
# when no such process runs (or /proc has no executables to read). The progress lines report it, so
# a killed job's log shows whether the test process grew with the tests done or sat at a plateau.
test_binary_resident_mib() {
  local binary exe pid rss best=-1
  binary=$(readlink -f "$1" 2>/dev/null) || return 0
  for exe in /proc/[0-9]*/exe; do
    [ "$(readlink "$exe" 2>/dev/null)" = "$binary" ] || continue
    pid=${exe#/proc/}
    pid=${pid%/exe}
    rss=$(awk '$1 == "VmRSS:" { print int($2 / 1024) }' "/proc/$pid/status" 2>/dev/null) || continue
    [ -z "$rss" ] || [ "$rss" -le "$best" ] || best=$rss
  done
  [ "$best" -lt 0 ] || echo "$best"
}

# The slowest tests of a log written with --report-time, longest first.
test_binary_slowest() {
  sed -n -E 's/^test (.*) \.\.\. (ok|FAILED) <([0-9.]+)s>$/\3 \1/p' "$1" |
    sort -rn | awk -v limit="${KRUSTY_TEST_SLOWEST:-20}" 'NR <= limit'
}

# The log without its passing-test lines.
test_binary_replay() {
  grep -v -E '^test .* \.\.\. ok( <[0-9.]+s>)?$' "$1" || true
}

run_test_binary() {
  local name="$1" seconds="$2" binary="$3" log pid resident status=0
  local interval="${KRUSTY_TEST_PROGRESS_SECONDS:-60}" started=$SECONDS next
  shift 2
  local -a timing=() bootstrap=()
  if [ "${KRUSTY_TEST_REPORT_TIME:-0}" = 1 ]; then
    timing=(-Z unstable-options --report-time)
    bootstrap=(env RUSTC_BOOTSTRAP=1)
  fi
  log="$(mktemp)"
  phase_begin "$name"
  run_with_deadline "$seconds" ${bootstrap[@]+"${bootstrap[@]}"} "$@" ${timing[@]+"${timing[@]}"} >"$log" 2>&1 &
  pid=$!
  next=$((started + interval))
  while kill -0 "$pid" 2>/dev/null; do
    sleep 1
    if [ "$SECONDS" -ge "$next" ] && kill -0 "$pid" 2>/dev/null; then
      resident=$(test_binary_resident_mib "$binary")
      echo "${phase_log_prefix}: ${name} $(test_binary_progress "$log") tests in $((SECONDS - started))s${resident:+, ${resident} MiB resident}" >&2
      next=$((next + interval))
    fi
  done
  wait "$pid" || status=$?
  echo "${phase_log_prefix}: ${name} $(test_binary_progress "$log") tests" >&2
  phase_end "$name"
  if [ "${#timing[@]}" -gt 0 ]; then
    echo "${phase_log_prefix}: ${name} slowest tests (seconds):" >&2
    test_binary_slowest "$log" | sed "s/^/${phase_log_prefix}:   /" >&2
  fi
  if [ "$status" -ne 0 ]; then
    [ "$status" -ne 124 ] || echo "${phase_log_prefix}: TIMEOUT after ${seconds}s" >>"$log"
    echo "${phase_log_prefix}: $1 exited with status $status" >&2
    test_binary_replay "$log" >&2
  fi
  rm -f "$log"
  return "$status"
}
