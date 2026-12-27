#!/usr/bin/env bash
# Exercise scripts/build-lock.sh with cheap stand-ins for a build: two commands take turns, a killed
# holder frees the lock at once, a lock-free run skips the wait, and a host without `flock` still
# runs the command. No cargo is involved.
set -euo pipefail

source_scripts="$(cd "$(dirname "$0")" && pwd)"
work=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
export KRUSTY_BUILD_LOCK="$work/build.lock"
unset KRUSTY_SMOKE_NO_BUILD_LOCK
source "$source_scripts/build-lock.sh"

failures=0
fail() {
    echo "FAIL: $*" >&2
    failures=$((failures + 1))
}

# Two builds started together run one after another: the intervals they occupy do not overlap.
timed() { # <name>
    echo "$1 start $(date +%s.%N)" >>"$work/events"
    sleep 1
    echo "$1 end $(date +%s.%N)" >>"$work/events"
}
with_build_lock timed first 2>"$work/first.err" &
first=$!
sleep 0.3
with_build_lock timed second 2>"$work/second.err" &
second=$!
wait "$first" "$second"
sequence=$(sort -k3,3n "$work/events" | awk '{ print $1 " " $2 }' | tr '\n' ',')
[ "$sequence" = "first start,first end,second start,second end," ] \
    || fail "two builds overlapped or ran out of order: $sequence"
grep -q '^smoke: waiting for another build' "$work/second.err" || fail "the second build did not say it waited"
grep -q '^smoke: waited ' "$work/second.err" || fail "the second build did not report its wait"
[ ! -s "$work/first.err" ] || fail "the first build printed: $(cat "$work/first.err")"

# Killing the holder (and the command it runs) frees the lock without a stale file to remove.
with_build_lock sleep 6123 &
holder=$!
sleep 0.3
{
    pkill -KILL -x -f "sleep 6123" || true
    kill -KILL "$holder" || true
    wait "$holder" || true
} 2>/dev/null
began=$SECONDS
with_build_lock true 2>"$work/after-kill.err" || fail "the build after a killed holder failed"
[ $((SECONDS - began)) -le 3 ] || fail "the lock was still held after its holder was killed"
[ ! -s "$work/after-kill.err" ] || fail "a free lock printed: $(cat "$work/after-kill.err")"

# A failing command's status is the caller's.
status=0
with_build_lock bash -c 'exit 7' || status=$?
[ "$status" = 7 ] || fail "the command's status is kept: got $status"

# KRUSTY_SMOKE_NO_BUILD_LOCK=1 does not wait for a holder.
with_build_lock sleep 6123 &
holder=$!
sleep 0.3
began=$SECONDS
KRUSTY_SMOKE_NO_BUILD_LOCK=1 with_build_lock true || fail "the lock-free run failed"
[ $((SECONDS - began)) -le 2 ] || fail "KRUSTY_SMOKE_NO_BUILD_LOCK=1 waited for the holder"
{
    pkill -KILL -x -f "sleep 6123" || true
    kill -KILL "$holder" || true
    wait "$holder" || true
} 2>/dev/null

# Without flock the command still runs, after a note.
mkdir "$work/bin"
for tool in bash true cat date printf; do ln -s "$(command -v $tool)" "$work/bin/$tool"; done
note=$(PATH="$work/bin" bash -c "source '$source_scripts/build-lock.sh'; with_build_lock true" 2>&1) \
    || fail "a host without flock failed to run the command"
case "$note" in *"flock is not installed"*) ;; *) fail "no note without flock: '$note'" ;; esac

[ "$failures" -eq 0 ] || exit 1
echo "build lock tests passed"
