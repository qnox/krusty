#!/usr/bin/env bash
# Exercise scripts/quiet-test-binary.sh against stand-in libtest binaries: a passing run prints only
# its phase and progress lines, a failing run replays everything but the passing-test lines, and a
# run past its deadline reports the timeout and returns 124.
set -euo pipefail
unset KRUSTY_TEST_REPORTS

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

# A case's output can hold a NUL or a byte no encoding accepts. The replay is the only record of
# what failed, so none of it may be dropped.
cat >"$fixture/bytes" <<'EOF'
#!/usr/bin/env bash
echo
echo "running 1 test"
printf 'source with \0 and \377 in it\n'
echo "test a::bytes ... FAILED"
exit 101
EOF
chmod +x "$fixture/bytes"
LC_ALL=C.UTF-8 run bytes 101 10 "$fixture/bytes"
grep -a -q -x 'test a::bytes ... FAILED' "$fixture/bytes.err" \
    && LC_ALL=C grep -a -q '^source with .* in it$' "$fixture/bytes.err" \
    || fail "a log holding non-text bytes lost its failure:"$'\n'"$(cat -v "$fixture/bytes.err")"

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

# With KRUSTY_TEST_REPORTS the binary writes JSON events: the log still reads as libtest's text, and
# cargo2junit gets a stream it can finish, whether or not the run did. The stand-in converter keeps
# what it was given.
mkdir -p "$fixture/bin" "$fixture/reports"
cat >"$fixture/bin/cargo2junit" <<'EOF'
#!/usr/bin/env bash
echo "suite $TEST_SUITE_NAME_PREFIX"
cat
exit 1
EOF
cat >"$fixture/json" <<'EOF'
#!/usr/bin/env bash
[ "${RUSTC_BOOTSTRAP:-}" = 1 ] && [ "$*" = "--test-threads=2 -Z unstable-options --report-time --format json" ] || exit 3
echo '{ "type": "suite", "event": "started", "test_count": 3 }'
echo '{ "type": "test", "event": "started", "name": "a::one" }'
echo "a note that bypassed the capture"
echo '{ "type": "test", "name": "a::one", "event": "ok", "exec_time": 0.5 }'
echo '{ "type": "test", "event": "started", "name": "a::two" }'
echo '{ "type": "test", "name": "a::two", "event": "failed", "exec_time": 1.25, "stdout": "expected 1, got 2\n  row: \u003ca\u003e\n" }'
echo '{ "type": "test", "event": "started", "name": "a::three" }'
EOF
cp "$fixture/json" "$fixture/json-slow"
echo 'sleep 30' >>"$fixture/json-slow"
cat >>"$fixture/json" <<'EOF'
echo '{ "type": "test", "name": "a::three", "event": "ignored" }'
echo '{ "type": "suite", "event": "failed", "passed": 1, "failed": 1, "ignored": 1, "measured": 0, "filtered_out": 7, "exec_time": 1.756 }'
exit 101
EOF
chmod +x "$fixture/bin/cargo2junit" "$fixture/json" "$fixture/json-slow"

PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" run json 101 10 "$fixture/json"
expected="probe: phase start json
probe: json 3/3 tests
probe: phase json 0s
probe: $fixture/json exited with status 101

running 3 tests
a note that bypassed the capture
test a::two ... FAILED <1.25s>
test a::three ... ignored

failures:

---- a::two stdout ----
expected 1, got 2
  row: <a>

failures:
    a::two

test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 7 filtered out; finished in 1.76s"
[ "$(sed 's/ [0-9]*s$/ 0s/' "$fixture/json.err")" = "$expected" ] \
    || fail "JSON run printed:"$'\n'"$(cat "$fixture/json.err")"
[ "$(head -n 1 "$fixture/reports/json.xml")" = "suite json" ] || fail "the report's suite is not named after its phase"
[ "$(tail -n +2 "$fixture/reports/json.xml" | jq -rs 'map("\(.type) \(.event) \(.name // "")") | join("\n")')" = "suite started 
test started a::one
test ok a::one
test started a::two
test failed a::two
test started a::three
test ignored a::three
suite failed " ] || fail "a finished run's events changed:"$'\n'"$(cat "$fixture/reports/json.xml")"

PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" run json-slow 124 2 "$fixture/json-slow"
[ "$(tail -n +2 "$fixture/reports/json-slow.xml" | tail -n 2 | jq -rsc '.[] | [.event, .name, .stdout, .passed, .failed]')" = '["failed","a::three","still running when the run timed out after 2s\n",null,null]
["failed",null,null,1,2]' ] || fail "a timed-out run's report is not complete:"$'\n'"$(cat "$fixture/reports/json-slow.xml")"
grep -q -x 'test a::three was still running' "$fixture/json-slow.err" \
    || fail "a timed-out run does not name its running test:"$'\n'"$(cat "$fixture/json-slow.err")"
grep -q -x 'probe: TIMEOUT after 2s' "$fixture/json-slow.err" \
    || fail "a timed-out JSON run did not report its timeout"

# A second phase of the same name keeps the first one's report.
cp "$fixture/reports/json.xml" "$fixture/first.xml"
PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" run json 101 10 "$fixture/json"
cmp "$fixture/first.xml" "$fixture/reports/json.xml" && cmp "$fixture/first.xml" "$fixture/reports/json-2.xml" \
    || fail "a second phase of one name did not get a report of its own"

# A converter that dies leaves no part of a report behind, and the missing report is named.
cp "$fixture/bin/cargo2junit" "$fixture/cargo2junit"
for death in 'exit 101' 'echo part; exit 101' 'exit 1'; do
    printf '#!/usr/bin/env bash\ncat >/dev/null\n%s\n' "$death" >"$fixture/bin/cargo2junit"
    PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" run json-dead 101 10 "$fixture/json"
    [ -z "$(find "$fixture/reports" -name 'json-dead*')" ] || fail "a converter that dies ($death) left a file"
    grep -q -x 'probe: no JUnit report of json-dead: cargo2junit failed' "$fixture/json-dead.err" \
        || fail "a converter that dies ($death) is not named:"$'\n'"$(cat "$fixture/json-dead.err")"
done
mv "$fixture/cargo2junit" "$fixture/bin/cargo2junit"

# Without the converter the run and its log are the same, and the missing report is named.
rm "$fixture/reports/json.xml"
mkdir "$fixture/tools"
for tool in awk bash cat env grep jq mktemp mkdir mv perl rm sed sleep date dirname readlink sort head tail tr; do
    ln -s "$(command -v "$tool")" "$fixture/tools/$tool"
done
PATH="$fixture/tools" KRUSTY_TEST_REPORTS="$fixture/reports" run json-bare 101 10 "$fixture/json"
grep -q -x 'probe: no JUnit report of json-bare: cargo2junit is not installed' "$fixture/json-bare.err" \
    || fail "a missing converter is not named:"$'\n'"$(cat "$fixture/json-bare.err")"
grep -q -x '    a::two' "$fixture/json-bare.err" || fail "a run without a converter lost its log"

# The resident-memory figure comes from the process running the named executable, and is empty for
# an executable nothing runs. A host without procfs has no executables to read, so it reports none.
[ -z "$(test_binary_resident_mib "$fixture/never-run")" ] \
    || fail "an executable nothing runs reported resident memory"
if [ -d /proc/self ]; then
    # bash is one program whatever its name, unlike a multicall coreutils `sleep`; the trailing `:`
    # keeps it from exec-ing the sleep, so the process keeps the copied executable.
    cp "$(command -v bash)" "$fixture/resident-probe"
    "$fixture/resident-probe" -c 'sleep 30; :' &
    probe_pid=$!
    sleep 1
    resident=$(test_binary_resident_mib "$fixture/resident-probe")
    kill "$probe_pid" 2>/dev/null || true
    [[ $resident =~ ^[0-9]+$ ]] \
        || fail "a running executable reported no resident memory"
fi

if [ "$failures" -ne 0 ]; then
    echo "quiet-test-binary: $failures failure(s)" >&2
    exit 1
fi
echo "quiet-test-binary: ok"
