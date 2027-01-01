#!/usr/bin/env bash
# Exercise scripts/rustc-memory-admission.sh with a stand-in rustc: compiles that fit run together,
# one that does not waits and lends its jobserver token meanwhile, an oversized one runs alone, and
# a finished or killed compile frees its place.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
wrapper=$repo/scripts/rustc-memory-admission.sh
if ! command -v flock >/dev/null 2>&1; then
  echo "rustc-memory-admission: skipped, flock is not installed"
  exit 0
fi
fixture=$(mktemp -d)
pids=()
cleanup() {
  [ "${#pids[@]}" = 0 ] || kill "${pids[@]}" 2>/dev/null || true
  rm -rf "${fixture:?}"
}
trap cleanup EXIT
unset CARGO_MAKEFLAGS CARGO_PKG_NAME KRUSTY_INNER_RUSTC_WRAPPER KRUSTY_HARNESS_OPT_LEVEL

# The stand-in notes that it started, then runs until its release file appears.
cat >"$fixture/rustc" <<'STANDIN'
#!/usr/bin/env bash
: >"$STANDIN_DIR/$STANDIN_NAME.started"
while [ ! -e "$STANDIN_DIR/$STANDIN_NAME.release" ] && [ -d "$STANDIN_DIR" ]; do sleep 0.05; done
exit "${STANDIN_STATUS:-0}"
STANDIN
chmod +x "$fixture/rustc"

failures=0
fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}

# compile <name> <package> <crate> [rustc arguments...]: a compile in the background.
compile() {
  local name=$1 package=$2 crate=$3
  shift 3
  CARGO_PKG_NAME=$package STANDIN_DIR=$fixture STANDIN_NAME=$name KRUSTY_RUSTC_LEDGER=$fixture/ledger \
    KRUSTY_RUSTC_MEMORY_MIB=$budget KRUSTY_RUSTC_ADMISSION_POLL_SECONDS=0.1 \
    "$wrapper" "$fixture/rustc" --crate-name "$crate" "$@" &
  pids+=($!)
}
started() { # <name>: within ten seconds
  local i
  for ((i = 0; i < 200; i++)); do
    [ ! -e "$fixture/$1.started" ] || return 0
    sleep 0.05
  done
  return 1
}
waits() { # <name>: has not started after several polls
  sleep 0.6
  [ ! -e "$fixture/$1.started" ]
}
finish() { : >"$fixture/$1.release"; }
next_case() {
  wait
  pids=()
  rm -f "${fixture:?}"/*.started "${fixture:?}"/*.release
}
link=--emit=dep-info,metadata,link

# 8000 MiB holds the library (7168) alone, and two small crates (896 each) together.
budget=8000
compile small-a demo demo "$link"
compile small-b demo demo "$link"
started small-a && started small-b || fail "two compiles that fit run together"
compile library krusty krusty "$link"
waits library || fail "the library waits while it does not fit beside the running compiles"
finish small-a
waits library || fail "the library still waits beside one small compile"
finish small-b
started library || fail "the library starts once it fits"
finish library
next_case

# A compile larger than the whole budget runs, alone.
compile harness krusty krusty --test "$link"
started harness || fail "an oversized compile runs when nothing else does"
compile after demo demo "$link"
waits after || fail "nothing starts beside an oversized compile"
finish harness
started after || fail "the next compile starts when the oversized one ends"
finish after
next_case

# A lint compile (metadata only) is held to its own, smaller peak.
compile checked krusty krusty --emit=dep-info,metadata
compile beside demo demo "$link"
started checked && started beside || fail "a check of the library leaves room beside it"
finish checked
finish beside
next_case

# A killed compile leaves no place taken.
compile killed krusty krusty "$link"
started killed || fail "the killed compile starts"
killed=${pids[0]}
pkill -KILL -P "$killed" 2>/dev/null || true
kill -KILL "$killed" 2>/dev/null || true
wait "$killed" 2>/dev/null || true
pids=()
compile following krusty krusty "$link"
started following || fail "a killed compile's place is free"
finish following
next_case

# A waiting compile lends its job token to the jobserver and takes one back before it starts.
mkfifo "$fixture/jobserver"
exec 6<>"$fixture/jobserver"
compile holder krusty krusty "$link"
started holder || fail "the holder starts"
CARGO_MAKEFLAGS="-j --jobserver-auth=fifo:$fixture/jobserver" compile waiter krusty krusty "$link"
token=
read -r -N1 -t 10 -u 6 token || true
[ "$token" = '|' ] || fail "a waiting compile lends its token"
finish holder
waits waiter || fail "a compile does not start before it has a token again"
printf '|' >&6
started waiter || fail "the waiter starts once it holds a token"
if read -r -N1 -t 0.3 -u 6 token; then fail "the waiter keeps the token it took back"; fi
finish waiter
next_case

# Cargo hands its jobserver down on whatever descriptors it has free, small numbers included. The
# wrapper's own files must not take their place.
mkfifo "$fixture/inherited"
exec 7<>"$fixture/inherited" 8<>"$fixture/inherited"
compile first krusty krusty "$link"
started first || fail "the first compile starts"
CARGO_MAKEFLAGS="-j --jobserver-auth=7,8" compile second krusty krusty "$link"
token=
read -r -N1 -t 10 -u 7 token || true
[ "$token" = '|' ] || fail "the token is lent to the jobserver on descriptors 7 and 8"
printf '|' >&8
finish first
started second || fail "the waiter takes its token back from descriptors 7 and 8"
finish second
next_case
exec 7>&- 8>&-

# The unit-test harness is compiled without incremental state; every other compile keeps it.
printf '#!/usr/bin/env bash\nprintf "%%s " "$@"\n' >"$fixture/echo-rustc"
chmod +x "$fixture/echo-rustc"
passed() { # <rustc arguments...>: what reaches rustc
  CARGO_PKG_NAME=krusty KRUSTY_RUSTC_LEDGER=$fixture/ledger KRUSTY_RUSTC_MEMORY_MIB=100000 \
    "$wrapper" "$fixture/echo-rustc" --crate-name krusty "$@"
}
incremental=(-C opt-level=2 -C incremental=/t/inc "$link")
[ "$(passed --test "${incremental[@]}")" = "--crate-name krusty --test -C opt-level=2 $link " ] ||
  fail "the harness loses its incremental session"
[ "$(passed "${incremental[@]}")" = "--crate-name krusty -C opt-level=2 -C incremental=/t/inc $link " ] ||
  fail "the library keeps its incremental session"

# A caller can lower the harness's optimization; nothing else changes.
[ "$(passed --test "${incremental[@]}")" = "--crate-name krusty --test -C opt-level=2 $link " ] ||
  fail "without the setting the harness keeps its optimization"
[ "$(KRUSTY_HARNESS_OPT_LEVEL=0 passed --test "${incremental[@]}")" = "--crate-name krusty --test -C opt-level=0 $link " ] ||
  fail "the harness takes the requested optimization"
[ "$(KRUSTY_HARNESS_OPT_LEVEL=0 passed --test -Copt-level=2 "$link")" = "--crate-name krusty --test -Copt-level=0 $link " ] ||
  fail "the joined spelling of the option is replaced too"
[ "$(KRUSTY_HARNESS_OPT_LEVEL=0 passed "${incremental[@]}")" = "--crate-name krusty -C opt-level=2 -C incremental=/t/inc $link " ] ||
  fail "the library keeps its optimization"

# The overridden harness is removed from the list of a build's artifacts, complete or not.
source "$repo/scripts/rustc-memory-budget.sh"
printf 'krusty\tlib\t%s\nkrusty_jvm\tlib\t%s\n' "$fixture/harness-bin" "$fixture/other-bin" >"$fixture/artifacts"
: >"$fixture/harness-bin"
: >"$fixture/other-bin"
KRUSTY_HARNESS_OPT_LEVEL= drop_overridden_harness "$fixture/artifacts"
[ -e "$fixture/harness-bin" ] || fail "a harness built as the profile says is kept"
KRUSTY_HARNESS_OPT_LEVEL=0 drop_overridden_harness "$fixture/artifacts"
[ ! -e "$fixture/harness-bin" ] || fail "an overridden harness is removed"
[ -e "$fixture/other-bin" ] || fail "no other binary is removed"
KRUSTY_HARNESS_OPT_LEVEL=0 drop_overridden_harness "" || fail "a run that built nothing has nothing to remove"

# Without a budget nothing is held back, and a displaced wrapper still runs rustc.
finish plain
printf '#!/usr/bin/env bash\n: >"$STANDIN_DIR/inner.ran"\nexec "$@"\n' >"$fixture/inner"
chmod +x "$fixture/inner"
status=0
STANDIN_DIR=$fixture STANDIN_NAME=plain STANDIN_STATUS=3 KRUSTY_INNER_RUSTC_WRAPPER=$fixture/inner \
  "$wrapper" "$fixture/rustc" --crate-name krusty "$link" || status=$?
[ "$status" = 3 ] || fail "rustc's exit status survives: got $status"
[ -e "$fixture/inner.ran" ] || fail "the displaced wrapper runs"

if ((failures)); then
  echo "$failures rustc-memory-admission check(s) failed" >&2
  exit 1
fi
echo "rustc-memory-admission: all checks passed"
