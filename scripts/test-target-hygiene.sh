#!/usr/bin/env bash
# Checks the incremental-session pruning of scripts/target-hygiene.sh against a stand-in target dir.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
holder=
cleanup() {
  [ -z "$holder" ] || kill "$holder" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
fail() {
  echo "FAIL: $*" >&2
  exit 1
}
# shellcheck source=target-hygiene.sh
source "$here/target-hygiene.sh"

target=$work/target
crate=$target/gate/incremental/krusty-abc123
mkdir -p "$crate"
session() { # <name> <age, as in touch -d "-<age>"> <kilobytes>
  mkdir "$crate/$1"
  head -c "$(($3 * 1024))" /dev/zero >"$crate/$1/query-cache.bin"
  touch -d "-$2" "$crate/$1"
}
# rustc names a finished session s-<stamp>-<id>-<svh> and locks it through s-<stamp>-<id>.lock.
session s-aaa-111-x1 '40 days' 4
session s-bbb-222-x2 '30 days' 2
session s-ccc-333-x3 '12 hours' 1 # younger than the cutoff: kept
session s-ddd-444-x4 '1 hour' 8   # newest finalized session: kept
session s-eee-555-working '90 days' 16
session s-fff-666-x6 '90 days' 32 # old, but locked by a running build below
for id in aaa-111 bbb-222 ccc-333 ddd-444 eee-555 fff-666; do : >"$crate/s-$id.lock"; done
# A second crate with a single old session keeps it as its newest.
mkdir -p "$target/gate/incremental/other-def456/s-ggg-777-x7"
touch -d '-60 days' "$target/gate/incremental/other-def456/s-ggg-777-x7"
# Outside the target, and a symlink into it: never touched.
mkdir -p "$work/outside/incremental/z-1/s-old-1-x" "$work/outside/incremental/z-1/s-old-2-x"
touch -d '-90 days' "$work/outside/incremental/z-1/s-old-1-x" "$work/outside/incremental/z-1/s-old-2-x"
ln -s "$work/outside" "$target/linked"
ln -s "$work/outside/incremental/z-1/s-old-1-x" "$crate/s-hhh-888-link"
touch -h -d '-90 days' "$crate/s-hhh-888-link"

flock -x "$crate/s-fff-666.lock" sleep 60 &
holder=$!
for _ in $(seq 50); do
  flock -n -x "$crate/s-fff-666.lock" true 2>/dev/null || break
  sleep 0.1
done
flock -n -x "$crate/s-fff-666.lock" true 2>/dev/null && fail "lock holder did not start"

listing() { (cd "$target" && find . -name 's-*' -not -name '*.lock' | sort); }
before=$(listing)

# Dry run: reports, deletes nothing.
dry=$(KRUSTY_TARGET_PRUNE_DRY_RUN=1 target_hygiene_prune_incremental "$target" 2>&1)
[ "$(listing)" = "$before" ] || fail "dry run deleted sessions"
# Sizes include the directory entry itself; compare the removed names and the summary shape instead.
got_names=$(printf '%s\n' "$dry" | sed -n 's/^run-tests.sh: would remove \(gate[^ ]*\) .*/\1/p')
[ "$got_names" = "gate/incremental/krusty-abc123/s-bbb-222-x2
gate/incremental/krusty-abc123/s-aaa-111-x1" ] || fail "dry-run list: $dry"

out=$(target_hygiene_prune_incremental "$target" 2>&1)
got_names=$(printf '%s\n' "$out" | sed -n 's/^run-tests.sh: removed \(gate[^ ]*\) .*/\1/p')
[ "$got_names" = "gate/incremental/krusty-abc123/s-bbb-222-x2
gate/incremental/krusty-abc123/s-aaa-111-x1" ] || fail "removed list: $out"
bytes=$(printf '%s\n' "$out" | sed -n 's/^run-tests.sh: removed 2 incremental session(s) older than 24h under .*: \([0-9]*\) bytes$/\1/p')
[ -n "$bytes" ] && [ "$bytes" -ge $(((2 + 4) * 1024)) ] && [ "$bytes" -lt $(((2 + 4) * 1024 + 65536)) ] ||
  fail "bytes line: $out"
[ "$bytes" = "$(printf '%s\n' "$dry" | sed -n 's/.*: \([0-9]*\) bytes$/\1/p')" ] || fail "dry-run and real byte counts differ"

after=$(listing)
[ "$after" = "$(printf '%s\n' "$before" | grep -v -e 's-aaa-111-x1$' -e 's-bbb-222-x2$')" ] || fail "kept set: $after"
for gone in aaa-111 bbb-222; do [ ! -e "$crate/s-$gone.lock" ] || fail "lock of $gone left behind"; done
for kept in ccc-333 ddd-444 eee-555 fff-666; do [ -e "$crate/s-$kept.lock" ] || fail "lock of $kept removed"; done
[ -d "$crate/s-fff-666-x6" ] || fail "session with a held lock was removed"
[ -d "$crate/s-eee-555-working" ] || fail "-working session was removed"
[ -d "$crate/s-ccc-333-x3" ] || fail "young session was removed"
[ -d "$crate/s-ddd-444-x4" ] || fail "newest finalized session was removed"
[ -d "$target/gate/incremental/other-def456/s-ggg-777-x7" ] || fail "a crate's only session was removed"
[ -d "$work/outside/incremental/z-1/s-old-1-x" ] && [ -d "$work/outside/incremental/z-1/s-old-2-x" ] ||
  fail "path outside the target was touched"
[ -L "$crate/s-hhh-888-link" ] || fail "symlinked session was removed"

# Nothing left to prune: silent.
out=$(target_hygiene_prune_incremental "$target" 2>&1)
[ -z "$out" ] || fail "second run printed: $out"
# A missing target is not an error.
target_hygiene_prune_incremental "$work/missing" || fail "missing target"
echo "ok"
