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
# With KRUSTY_TEST_REPORTS=<directory> the run also leaves `<phase name>.xml` there, a JUnit report with
# every test's time and each failure's whole output. libtest writes its events as JSON for it (unstable
# too) and cargo2junit converts them; the replayed log reads the same. A run that timed out or died
# reports the tests that were still running as failed. Without cargo2junit there is no report.
#
# It returns the binary's status (124 on timeout) and never exits the calling shell.

quiet_test_binary_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The log's announced test count and finished result lines, as `done/total`.
test_binary_progress() {
  awk '
    /^running [0-9]+ tests?$/ { total += $2 }
    /^test .* \.\.\. (ok|FAILED|ignored)/ { done++ }
    /^\{ *"type": *"suite", *"event": *"started"/ { match($0, /"test_count": *[0-9]+/); split(substr($0, RSTART, RLENGTH), count, ":"); total += count[2] }
    /^\{ *"type": *"test",.*"event": *"(ok|failed|ignored)"/ { done++ }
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

# Write the JUnit report of a run recorded as JSON events, and turn its log into the text libtest
# prints by default. The passing tests keep their lines for test_binary_slowest.
test_binary_report() {
  local name="$1" log="$2" status="$3" seconds="$4" ended text
  local filter="$quiet_test_binary_dir/libtest-events.jq" report="$KRUSTY_TEST_REPORTS/$name" copy=2
  ended="the test process ended with status $status while this test was running"
  [ "$status" -ne 124 ] || ended="still running when the run timed out after ${seconds}s"
  mkdir -p "$KRUSTY_TEST_REPORTS"
  # Two binaries of one name (a library's and a program's unit tests) are two phases of one name.
  while [ -e "$report.xml" ]; do
    report="$KRUSTY_TEST_REPORTS/$name-$copy"
    copy=$((copy + 1))
  done
  if ! command -v cargo2junit >/dev/null 2>&1; then
    echo "${phase_log_prefix}: no JUnit report of ${name}: cargo2junit is not installed" >&2
  elif grep -q '^{' "$log"; then
    # cargo2junit exits 1 when a test failed, after it wrote the report. Its default cut of an output
    # over 64 KiB drops rows and dies inside a multi-byte character, so no output reaches the limit.
    # A part of a report must not pass for one, so it gets its name when it is whole.
    jq -Rrn --arg mode events --arg ended "$ended" -f "$filter" "$log" \
      | { TEST_SUITE_NAME_PREFIX="$name" TEST_STDOUT_STDERR_MAX_LEN=1000000000 cargo2junit 2>/dev/null \
        || [ $? -eq 1 ]; } >"$report.part" || rm -f "$report.part"
    if [ -s "$report.part" ]; then
      mv "$report.part" "$report.xml"
    else
      rm -f "$report.part"
      echo "${phase_log_prefix}: no JUnit report of ${name}: cargo2junit failed" >&2
    fi
  fi
  text="$(mktemp)"
  if jq -Rrn --arg mode log --arg ended "$ended" -f "$filter" "$log" >"$text"; then
    mv "$text" "$log"
  else
    rm -f "$text"
  fi
}

# The log without its passing-test lines.
test_binary_replay() {
  grep -a -v -E '^test .* \.\.\. ok( <[0-9.]+s>)?$' "$1" || true
}

run_test_binary() {
  local name="$1" seconds="$2" binary="$3" log pid resident status=0
  local interval="${KRUSTY_TEST_PROGRESS_SECONDS:-60}" started=$SECONDS next
  shift 2
  local -a timing=() bootstrap=()
  if [ "${KRUSTY_TEST_REPORT_TIME:-0}" = 1 ] || [ -n "${KRUSTY_TEST_REPORTS:-}" ]; then
    timing=(-Z unstable-options --report-time)
    bootstrap=(env RUSTC_BOOTSTRAP=1)
  fi
  if [ -n "${KRUSTY_TEST_REPORTS:-}" ]; then
    timing+=(--format json)
    # A test that runs these scripts itself must not write into this run's reports.
    bootstrap=(env -u KRUSTY_TEST_REPORTS RUSTC_BOOTSTRAP=1)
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
  if [ -n "${KRUSTY_TEST_REPORTS:-}" ]; then
    test_binary_report "$name" "$log" "$status" "$seconds"
  fi
  if [ "${KRUSTY_TEST_REPORT_TIME:-0}" = 1 ]; then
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

# Run a focused libtest binary directly, its output passing straight through, or as run_test_binary
# when KRUSTY_TEST_REPORTS asks for a report. libtest leaves an uncaptured test's output out of its
# events, so a reported run drops --nocapture; a failed test's output is replayed either way.
#
#   run_focused_test_binary <phase name> <timeout seconds> <binary> [libtest arguments...]
run_focused_test_binary() {
  local name="$1" seconds="$2" arg
  shift 2
  if [ -z "${KRUSTY_TEST_REPORTS:-}" ]; then
    run_with_deadline "$seconds" "$@"
    return
  fi
  local -a captured=()
  for arg in "$@"; do
    [ "$arg" = --nocapture ] || captured+=("$arg")
  done
  run_test_binary "$name" "$seconds" "${captured[@]}"
}
