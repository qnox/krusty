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
# builds, which are most of a cold run's crates. (`build/<member>/` also holds the member's build
# script output, which is recomputed with it.)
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
# Cargo keeps a unit's fingerprint at `<profile>/.fingerprint/<package>-<hash>` or, from the layout
# that moves the build directory under `build/`, at `<profile>/build/<package>/<hash>/fingerprint`.
# Both are dropped, so the run is right under either, and the layout is not guessed from the toolchain.
for profile_dir in "$clippy_target"/*/; do
  while IFS= read -r member; do
    for stale in "$profile_dir.fingerprint/$member"-????????????????; do
      [ ! -e "$stale" ] || rm -rf "$stale"
    done
    rm -rf "${profile_dir}build/$member"
  done <<<"$members"
done

# `json-diagnostic-short` carries the text `short` prints, and what scripts/sarif-report.sh reads.
# KRUSTY_CLIPPY_MESSAGES names a file to keep the messages in.
output="${KRUSTY_CLIPPY_MESSAGES:-$(mktemp)}"
[ -n "${KRUSTY_CLIPPY_MESSAGES:-}" ] || trap 'rm -f "$output"' EXIT
rendered() { jq -r 'select(.reason == "compiler-message") | .message.rendered // empty' "$output"; }
# CI forces colored Cargo output globally. The parser below consumes the redirected file, so
# override that setting here: an ANSI prefix before the path would make every diagnostic miss
# the anchored expression and falsely report an empty finding set.
if ! CARGO_TERM_COLOR=never CARGO_TARGET_DIR="$clippy_target" cargo clippy --workspace --all-targets --all-features --message-format=json-diagnostic-short >"$output"; then
  rendered >&2
  "$(dirname "$0")/sarif-report.sh" clippy "$output"
  exit 1
fi
# Cargo prints a diagnostic of several targets once, but its messages repeat it for each.
rendered | awk '!seen[$0]++' \
  | sed -nE 's/^([^:]+):[0-9]+:[0-9]+: warning: (.*)$/\1\t\2/p' \
  | LC_ALL=C sort | uniq -c | sed -E 's/^ *([0-9]+) /\1\t/' | LC_ALL=C sort
