#!/usr/bin/env bash
# Exercise scripts/clippy-findings.sh against a disposable workspace: a finding in a member that did
# not change since the last run is reported again (cargo does not re-emit a fresh crate's
# diagnostics), and a dependency outside the workspace is not linted again.
set -euo pipefail
unset KRUSTY_TEST_REPORTS

script="$(cd "$(dirname "$0")" && pwd)/clippy-findings.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/ext/src" "$fixture/ws/app/src" "$fixture/ws/other/src"
cat >"$fixture/ext/Cargo.toml" <<'T'
[package]
name = "ext"
version = "0.0.1"
edition = "2021"
[workspace]
T
echo 'pub fn one() -> u32 { 1 }' >"$fixture/ext/src/lib.rs"
cat >"$fixture/ws/Cargo.toml" <<'T'
[workspace]
members = ["app", "other"]
resolver = "2"
T
cat >"$fixture/ws/app/Cargo.toml" <<'T'
[package]
name = "app"
version = "0.0.1"
edition = "2021"
[dependencies]
ext = { path = "../../ext" }
T
cat >"$fixture/ws/app/src/lib.rs" <<'T'
pub fn cloned() -> u32 {
    let x = ext::one();
    x.clone()
}
T
cat >"$fixture/ws/other/Cargo.toml" <<'T'
[package]
name = "other"
version = "0.0.1"
edition = "2021"
T
echo 'pub fn fine() {}' >"$fixture/ws/other/src/lib.rs"

cd "$fixture/ws"
export KRUSTY_CLIPPY_TARGET="$fixture/target"
expected="$(printf '1\tapp/src/lib.rs\tusing `clone` on type `u32` which implements the `Copy` trait: help: try removing the `clone` call: `x`')"
first="$(bash "$script")"
[ "$first" = "$expected" ] || { echo "first run reported:"; echo "$first"; echo "expected:"; echo "$expected"; exit 1; }
# Whichever profile or target directory the caller's Cargo environment selects.
# (`.fingerprint/ext-<hash>` or, in the newer layout, `build/ext/<hash>/fingerprint`).
ext_fingerprint="$(find "$fixture/target" -type d \( -path '*/.fingerprint/ext-*' -o -path '*/build/ext/*/fingerprint' \) | head -n 1)"
[ -n "$ext_fingerprint" ] || { echo "no fingerprint for the dependency under $fixture/target" >&2; find "$fixture/target" -maxdepth 3 >&2; exit 1; }
# A restored CI target can hold a fresh fingerprint without the diagnostics cargo replays for it
# (the `output-*` files); only a unit that is dirty re-emits them.
find "$fixture/target" \( -path '*/.fingerprint/*' -o -path '*/fingerprint/*' \) -name 'output-*' -delete
ext_stamp="$(stat -c %Y.%y "$ext_fingerprint"/*)"
second="$(bash "$script")"
[ "$second" = "$expected" ] || { echo "second run reported:"; echo "$second"; exit 1; }
[ "$(stat -c %Y.%y "$ext_fingerprint"/*)" = "$ext_stamp" ] || { echo "the dependency was linted again" >&2; exit 1; }

# With reports asked for, clippy-sarif gets what failed the check, each diagnostic once: the findings
# a baseline check names, or the errors of a build that did not compile. The stand-in converter
# prints what it was given.
mkdir -p "$fixture/bin"
cat >"$fixture/bin/clippy-sarif" <<'T'
#!/usr/bin/env bash
jq -r '"\(.message.level) \(.message.spans[0].file_name):\(.message.spans[0].line_start) \(.message.message)"'
T
chmod +x "$fixture/bin/clippy-sarif"
export PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports"
report="$(dirname "$script")/sarif-report.sh"
cat >>app/src/lib.rs <<'T'
pub fn returned() -> u32 {
    return 1;
}
T
KRUSTY_CLIPPY_MESSAGES="$fixture/messages" bash "$script" >"$fixture/findings"
[ "$(wc -l <"$fixture/findings")" -eq 2 ] || { echo "two findings reported as:"; cat "$fixture/findings"; exit 1; }
bash "$report" clippy "$fixture/messages"
[ ! -e "$fixture/reports" ] || { echo "a build without errors has a report" >&2; exit 1; }
grep -F 'unneeded `return`' "$fixture/findings" | cut -f 2- >"$fixture/new"
bash "$report" clippy "$fixture/messages" "$fixture/new"
expected='warning app/src/lib.rs:6 unneeded `return` statement'
[ "$(cat "$fixture/reports/clippy.sarif")" = "$expected" ] \
  || { echo "the report of a new finding holds:"; cat "$fixture/reports/clippy.sarif"; exit 1; }
echo 'pub fn wrong() -> u32 { "a" }' >>app/src/lib.rs
if bash "$script" >/dev/null 2>"$fixture/errors"; then
  echo "clippy-findings passed a workspace that does not compile" >&2
  exit 1
fi
grep -q '^app/src/lib.rs:8:[0-9]*: error\[E0308\]: mismatched types' "$fixture/errors" \
  || { echo "the compile error is not in the log:"; cat "$fixture/errors"; exit 1; }
[ "$(cat "$fixture/reports/clippy.sarif")" = 'error app/src/lib.rs:8 mismatched types' ] \
  || { echo "the report of a compile error holds:"; cat "$fixture/reports/clippy.sarif"; exit 1; }
echo "clippy findings tests passed"
