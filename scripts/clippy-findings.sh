#!/usr/bin/env bash
# The clippy findings of the workspace as a stable, line-number-independent fingerprint set, one
# `<count><TAB><file><TAB><message>` row per file+message, so a new occurrence bumps the count.
# Run by `just clippy-findings`, which `just clippy-baseline-check` and scripts/smoke.sh read.
#
# Cargo does not re-emit the diagnostics of a crate it finds fresh, so every workspace member must
# be linted again on every run, whatever the cache holds. The third-party dependencies need not:
# they are linted with their lints capped and never contribute a finding, so their checked
# artifacts stay in the Clippy target and only the members' own fingerprints are dropped. That
# is the whole workspace's build scripts and libraries, binaries and tests, and none of the dependency
# builds, which are most of a cold run's crates.
#
# Dropping the fingerprints is done by name instead of `cargo clean -p`: on a restored CI target
# `cargo clean -p` can report `Removed 0 files` and leave every first-party artifact fresh, which
# produced a false-empty finding set. A missing fingerprint always makes the unit dirty.
#
# The Clippy target is its own directory ($KRUSTY_CLIPPY_TARGET, default target/clippy-baseline), so
# neither the lint nor its cleaning touches the gate-profile test build.
set -euo pipefail

clippy_target="${KRUSTY_CLIPPY_TARGET:-$PWD/target/clippy-baseline}"
mkdir -p "$clippy_target"
members="$(cargo metadata --format-version 1 --no-deps | jq -r '.packages[].name')"
[ -n "$members" ] || { echo "clippy-findings: the workspace has no members" >&2; exit 1; }
# The dev profile's directory holds the check artifacts; a fingerprint directory is `<package>-<hash>`.
for fingerprints in "$clippy_target"/*/.fingerprint; do
  [ -d "$fingerprints" ] || continue
  while IFS= read -r member; do
    for stale in "$fingerprints/$member"-????????????????; do
      [ ! -e "$stale" ] || rm -rf "$stale"
    done
  done <<<"$members"
done

output=$(mktemp)
trap 'rm -f "$output"' EXIT
# CI forces colored Cargo output globally. The parser below consumes the redirected file, so
# override that setting here: an ANSI prefix before the path would make every diagnostic miss
# the anchored expression and falsely report an empty finding set.
if ! CARGO_TERM_COLOR=never CARGO_TARGET_DIR="$clippy_target" cargo clippy --workspace --all-targets --all-features --message-format=short >"$output" 2>&1; then
  cat "$output" >&2
  exit 1
fi
sed -nE 's/^([^:]+):[0-9]+:[0-9]+: warning: (.*)$/\1\t\2/p' "$output" \
  | LC_ALL=C sort | uniq -c | sed -E 's/^ *([0-9]+) /\1\t/' | LC_ALL=C sort
