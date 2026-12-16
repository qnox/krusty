#!/usr/bin/env bash
# Exercise scripts/quiet-test-binary.sh against stand-in libtest binaries: a passing run prints only
# its phase and progress lines, a failing run replays everything but the passing-test lines, and a
# run past its deadline reports the timeout and returns 124.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
source "$repo/scripts/test-deadline.sh"
source "$repo/scripts/phase-timing.sh"
source "$repo/scripts/quiet-test-binary.sh"
phase_log_prefix=probe

cat >"$fixture/passing" <<'EOF'
#!/usr/bin/env bash
echo
echo "running 3 tests"
echo "test a::one ... ok"
echo "warning: a note on stderr" >&2
echo "test a::two ... ok"
echo "test a::three ... ignored"
echo
echo "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s"
EOF
cat >"$fixture/failing" <<'EOF'
#!/usr/bin/env bash
echo
echo "running 3 tests"
echo "test a::one ... ok"
echo "test a::two ... FAILED"
echo "test a::three ... ok"
echo
echo "failures:"
echo
echo "---- a::two stdout ----"
echo "thread 'a::two' panicked at tests/a.rs:3:5:"
echo "expected 1, got 2"
echo
echo "failures:"
echo "    a::two"
echo
echo "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
exit 101
EOF
cat >"$fixture/slow" <<'EOF'
#!/usr/bin/env bash
echo
echo "running 2 tests"
echo "test a::one ... ok"
sleep 30
EOF
chmod +x "$fixture/passing" "$fixture/failing" "$fixture/slow"

failures=0
fail() {
    echo "FAIL $*" >&2
    failures=$((failures + 1))
}

# run <name> <expected status> <timeout> <binary>: the function's stderr lands in $fixture/<name>.err.
run() {
    local status=0
    run_test_binary "$1" "$3" "$4" --test-threads=2 >"$fixture/$1.out" 2>"$fixture/$1.err" || status=$?
    [ "$status" -eq "$2" ] || fail "$1: expected status $2, got $status"
    [ ! -s "$fixture/$1.out" ] || fail "$1: wrote to stdout: $(cat "$fixture/$1.out")"
}

run passing 0 10 "$fixture/passing"
expected="probe: phase start passing
probe: passing 3/3 tests
probe: phase passing 0s"
[ "$(sed 's/ [0-9]*s$/ 0s/' "$fixture/passing.err")" = "$expected" ] \
    || fail "passing run printed:"$'\n'"$(cat "$fixture/passing.err")"

run failing 101 10 "$fixture/failing"
expected="probe: phase start failing
probe: failing 3/3 tests
probe: phase failing 0s
probe: $fixture/failing exited with status 101

running 3 tests
test a::two ... FAILED

failures:

---- a::two stdout ----
thread 'a::two' panicked at tests/a.rs:3:5:
expected 1, got 2

failures:
    a::two

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
[ "$(sed 's/ [0-9]*s$/ 0s/' "$fixture/failing.err")" = "$expected" ] \
    || fail "failing run printed:"$'\n'"$(cat "$fixture/failing.err")"

KRUSTY_TEST_PROGRESS_SECONDS=1 run slow 124 3 "$fixture/slow"
grep -q -x 'probe: slow 1/2 tests in [0-9]*s' "$fixture/slow.err" \
    || fail "slow run printed no progress line:"$'\n'"$(cat "$fixture/slow.err")"
grep -q -x 'probe: TIMEOUT after 3s' "$fixture/slow.err" \
    || fail "slow run did not report its timeout:"$'\n'"$(cat "$fixture/slow.err")"
if grep -q -E '^test .* \.\.\. ok$' "$fixture/slow.err"; then
    fail "slow run replayed a passing test:"$'\n'"$(cat "$fixture/slow.err")"
fi

cat >"$fixture/timed" <<'EOF'
#!/usr/bin/env bash
[ "${RUSTC_BOOTSTRAP:-}" = 1 ] && [ "$*" = "--test-threads=2 -Z unstable-options --report-time" ] || exit 3
echo "running 3 tests"
echo "test a::one ... ok <0.5s>"
echo "test a::two ... ok <12.25s>"
echo "test a::three ... ok <3.0s>"
EOF
chmod +x "$fixture/timed"
KRUSTY_TEST_REPORT_TIME=1 run timed 0 10 "$fixture/timed"
expected="probe: phase start timed
probe: timed 3/3 tests
probe: phase timed 0s
probe: timed slowest tests (seconds):
probe:   12.25 a::two
probe:   3.0 a::three
probe:   0.5 a::one"
[ "$(sed 's/ [0-9]*s$/ 0s/' "$fixture/timed.err")" = "$expected" ] \
    || fail "timed run printed:"$'\n'"$(cat "$fixture/timed.err")"

# The resident-memory figure comes from the process running the named executable, and is empty for
# an executable nothing runs. A host without procfs has no executables to read, so it reports none.
[ -z "$(test_binary_resident_mib "$fixture/never-run")" ] \
    || fail "an executable nothing runs reported resident memory"
if [ -d /proc/self ]; then
    # The copy keeps the file name `sleep` in a directory of its own: a multi-call coreutils (uutils,
    # busybox) picks the command it runs from the name it was started under, which can be argv[0]
    # or the path it was executed from.
    mkdir "$fixture/resident-probe"
    cp "$(command -v sleep)" "$fixture/resident-probe/sleep"
    "$fixture/resident-probe/sleep" 30 &
    probe_pid=$!
    sleep 1
    resident=$(test_binary_resident_mib "$fixture/resident-probe/sleep")
    kill "$probe_pid" 2>/dev/null || true
    [[ $resident =~ ^[0-9]+$ ]] \
        || fail "a running executable reported no resident memory"
fi

if [ "$failures" -ne 0 ]; then
    echo "quiet-test-binary: $failures failure(s)" >&2
    exit 1
fi
echo "quiet-test-binary: ok"
