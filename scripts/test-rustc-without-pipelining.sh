#!/usr/bin/env bash
# Exercise scripts/rustc-without-pipelining.sh against a stand-in rustc: a named crate loses only
# its metadata artifact notification, every other crate and line passes through, and rustc's exit
# status survives the filter.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
wrapper=$repo/scripts/rustc-without-pipelining.sh
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT

# The stand-in prints one stdout line and, on stderr, a diagnostic and both artifact
# notifications in rustc's JSON form, then exits with STANDIN_STATUS.
cat > "$fixture/rustc" <<'EOF'
#!/usr/bin/env bash
echo "stdout line"
echo '{"$message_type":"diagnostic","message":"unused variable","rendered":"warning"}' >&2
echo '{"$message_type":"artifact","artifact":"/t/libdemo-1.rmeta","emit":"metadata"}' >&2
echo '{"$message_type":"artifact","artifact":"/t/libdemo-1.rlib","emit":"link"}' >&2
exit "${STANDIN_STATUS:-0}"
EOF
chmod +x "$fixture/rustc"

diagnostic='{"$message_type":"diagnostic","message":"unused variable","rendered":"warning"}'
metadata='{"$message_type":"artifact","artifact":"/t/libdemo-1.rmeta","emit":"metadata"}'
link='{"$message_type":"artifact","artifact":"/t/libdemo-1.rlib","emit":"link"}'

failures=0
fail() {
    echo "FAIL $1" >&2
    failures=$((failures + 1))
}

# run <crates> <status>: runs the wrapper; sets out, err and status.
run() {
    status=0
    KRUSTY_UNPIPELINED_CRATES=$1 STANDIN_STATUS=$2 "$wrapper" "$fixture/rustc" \
        --crate-name demo --edition=2021 src/lib.rs >"$fixture/out" 2>"$fixture/err" || status=$?
    out=$(cat "$fixture/out")
    err=$(cat "$fixture/err")
}

expect() {
    local name=$1 expected_err=$2 expected_status=$3
    [[ $out == "stdout line" ]] || fail "$name: stdout was '$out'"
    [[ $err == "$expected_err" ]] || fail "$name: stderr was:"$'\n'"$err"
    [[ $status == "$expected_status" ]] || fail "$name: exit status $status, expected $expected_status"
}

run demo 0
expect "named crate" "$diagnostic"$'\n'"$link" 0

run "other demo" 0
expect "named crate in a list" "$diagnostic"$'\n'"$link" 0

run demo 101
expect "named crate's failure" "$diagnostic"$'\n'"$link" 101

run other 0
expect "unnamed crate" "$diagnostic"$'\n'"$metadata"$'\n'"$link" 0

run "" 0
expect "no crates named" "$diagnostic"$'\n'"$metadata"$'\n'"$link" 0

run demox 0
expect "crate name prefix" "$diagnostic"$'\n'"$metadata"$'\n'"$link" 0

# Cargo's own `rustc -vV` probe has no --crate-name and passes through.
status=0
KRUSTY_UNPIPELINED_CRATES=demo STANDIN_STATUS=3 "$wrapper" "$fixture/rustc" -vV \
    >"$fixture/out" 2>"$fixture/err" || status=$?
[[ $status == 3 && $(cat "$fixture/err") == "$diagnostic"$'\n'"$metadata"$'\n'"$link" ]] \
    || fail "probe without a crate name"

if ((failures > 0)); then
    echo "$failures rustc-without-pipelining check(s) failed" >&2
    exit 1
fi
echo "rustc-without-pipelining: all checks passed"
