#!/usr/bin/env bash
# Exercise scripts/legacy-ratchet.sh against a disposable repository.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

# Hooks export repository-local settings that override even `git -C`. Never let fixture
# commands inherit the calling repository's object store, worktree, or index.
while IFS= read -r variable; do
    unset "$variable"
done < <(git rev-parse --local-env-vars)

script="$(cd "$(dirname "$0")" && pwd)/legacy-ratchet.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"
git init -q
mkdir -p src/bridge
cat >src/lib.rs <<'EOF'
fn unify_ty() {}
fn unify_ty_from_symbols() { unify_ty(); }
fn select_call() {}
pub fn select_property() {}
// not_fn select_decoy is not a declaration
fn reselect() {}
EOF
printf 'a\nb\n' >src/bridge.rs
printf 'c\nd\ne\n' >src/bridge/part.rs
printf 'not tracked\n' >src/bridge/untracked.rs
git add src/lib.rs src/bridge.rs src/bridge/part.rs
printf '# legacy surface\n2\tuses\tunify_ty\n2\tfns\tselect_\n5\tlines\tsrc/bridge*\n' >baseline.tsv

failures=0
fail() {
    echo "FAIL: $*" >&2
    failures=$((failures + 1))
}

expected_measure=$'2\tuses\tunify_ty\n2\tfns\tselect_\n5\tlines\tsrc/bridge*'
actual=$("$script" measure baseline.tsv)
[ "$actual" = "$expected_measure" ] || fail "measure: expected '$expected_measure', got '$actual'"

"$script" check baseline.tsv >/dev/null || fail "check rejected a tree at its baseline"

# A failed inventory read is an error, not an empty count: both modes fail and the baseline stays.
before=$(cat baseline.tsv)
GIT_DIR="$fixture/missing.git" "$script" check baseline.tsv >/dev/null 2>&1 &&
    fail "check accepted a failed inventory read"
GIT_DIR="$fixture/missing.git" "$script" tighten baseline.tsv >/dev/null 2>&1 &&
    fail "tighten accepted a failed inventory read"
[ "$(cat baseline.tsv)" = "$before" ] || fail "a failed inventory read rewrote '$(cat baseline.tsv)'"

# A new use of a ratcheted identifier fails the check; a longer identifier is not a use.
echo 'fn caller() { unify_ty(); unify_ty_from_symbols(); }' >>src/lib.rs
if errors=$("$script" check baseline.tsv 2>&1 >/dev/null); then
    fail "check accepted a new use"
elif [ "$(printf '%s\n' "$errors" | head -1)" != "legacy-ratchet: uses unify_ty is 3, above the 2 allowed." ]; then
    fail "check reported '$errors'"
fi
git checkout -q -- src/lib.rs

# A new tracked file under the ratcheted path counts once it is in the index.
git add src/bridge/untracked.rs
"$script" check baseline.tsv >/dev/null 2>&1 && fail "check accepted a grown bridge"
git rm -q --cached src/bridge/untracked.rs

# Deleting surface passes, and tighten lowers the row without touching the others.
printf 'fn unify_ty() {}\nfn select_call() {}\nfn select_property() {}\n' >src/lib.rs
"$script" check baseline.tsv >/dev/null || fail "check rejected a smaller surface"
"$script" tighten baseline.tsv >/dev/null
expected_baseline=$'# legacy surface\n1\tuses\tunify_ty\n2\tfns\tselect_\n5\tlines\tsrc/bridge*'
[ "$(cat baseline.tsv)" = "$expected_baseline" ] || fail "tighten wrote '$(cat baseline.tsv)'"

# Tighten never raises a row.
printf 'fn unify_ty() { unify_ty(); unify_ty(); }\nfn select_call() {}\nfn select_property() {}\n' >src/lib.rs
"$script" tighten baseline.tsv >/dev/null
[ "$(cat baseline.tsv)" = "$expected_baseline" ] || fail "tighten raised a row: '$(cat baseline.tsv)'"

# `matches`, `files` and `fields` rows count only non-test files, one regex, one struct.
mkdir -p src/tests
printf 'struct Ir {\n    pub a: u32,\n    pub(crate) b: u32,\n    c: u32,\n    /// doc: not a field\n}\nstruct Other {\n    z: u32,\n}\n' >src/ir.rs
printf 'fn f() { sink.error(1); sink.error(2); }\n' >src/diag.rs
printf 'fn t() { sink.error(1); }\n' >src/tests.rs
printf 'fn t() { sink.error(1); }\n' >src/tests/case.rs
printf 'fn t() { sink.error(1); }\n' >src/diag_tests.rs
git add src/ir.rs src/diag.rs src/tests.rs src/tests/case.rs src/diag_tests.rs
T=$'\t'
printf '2%smatches%s\\.error\\(%ssrc\n1%sfiles%s\\.error\\(%ssrc\n3%sfields%ssrc/ir.rs%sIr\n' \
    "$T" "$T" "$T" "$T" "$T" "$T" "$T" "$T" "$T" >shapes.tsv
expected_shapes=$'2\tmatches\t\\.error\\(\tsrc\n1\tfiles\t\\.error\\(\tsrc\n3\tfields\tsrc/ir.rs\tIr'
actual=$("$script" measure shapes.tsv)
[ "$actual" = "$expected_shapes" ] || fail "shapes: expected '$expected_shapes', got '$actual'"
"$script" check shapes.tsv >/dev/null || fail "check rejected shape rows at their baseline"
printf 'fn g() { sink.error(3); }\n' >>src/diag.rs
"$script" check shapes.tsv >/dev/null 2>&1 && fail "check accepted a new matched call"
git checkout -q -- src/diag.rs 2>/dev/null || printf 'fn f() { sink.error(1); sink.error(2); }\n' >src/diag.rs
printf 'struct Ir {\n    pub a: u32,\n    pub(crate) b: u32,\n    c: u32,\n    d: u32,\n}\n' >src/ir.rs
"$script" check shapes.tsv >/dev/null 2>&1 && fail "check accepted a new struct field"

# With KRUSTY_TEST_REPORTS, a failed check leaves a SARIF report of each row above its baseline,
# at that row of the baseline file; a passing check leaves none.
reports="$fixture/reports"
printf '# legacy surface\n2\tuses\tunify_ty\n5\tlines\tsrc/bridge*\n' >sarif.tsv
printf 'fn unify_ty() {}\nfn a() { unify_ty(); }\n' >src/lib.rs
KRUSTY_TEST_REPORTS="$reports" "$script" check sarif.tsv >/dev/null 2>&1 || fail "check rejected a tree at its baseline"
[ ! -e "$reports/legacy-ratchet.sarif" ] || fail "a passing check wrote a SARIF report"
printf 'fn unify_ty() {}\nfn a() { unify_ty(); unify_ty(); }\n' >src/lib.rs
KRUSTY_TEST_REPORTS="$reports" "$script" check sarif.tsv >/dev/null 2>&1 && fail "check accepted a new use"
sarif="$reports/legacy-ratchet.sarif"
if [ ! -s "$sarif" ]; then
    fail "a failed check wrote no SARIF report"
else
    got=$(jq -r '.version, (.runs[0].results | length), .runs[0].results[0].ruleId, .runs[0].results[0].level,
        .runs[0].results[0].message.text,
        .runs[0].results[0].locations[0].physicalLocation.artifactLocation.uri,
        .runs[0].results[0].locations[0].physicalLocation.region.startLine' "$sarif" 2>&1)
    want=$'2.1.0\n1\nlegacy-ratchet\nerror\nlegacy-ratchet: uses unify_ty is 3, above the 2 allowed.\nsarif.tsv\n2'
    [ "$got" = "$want" ] || fail "SARIF report: expected '$want', got '$got'"
fi
# A row whose subject has several fields keeps them all in the message.
printf '1\tmatches\t\\.error\\(\tsrc\n' >multi.tsv
KRUSTY_TEST_REPORTS="$reports" "$script" check multi.tsv >/dev/null 2>&1 && fail "check accepted more matched calls"
got=$(jq -r '.runs[0].results[0].message.text' "$reports/legacy-ratchet.sarif")
want=$'legacy-ratchet: matches \\.error\\(\tsrc is 2, above the 1 allowed.'
[ "$got" = "$want" ] || fail "multi-field SARIF message: expected '$want', got '$got'"
# Without the variable no report is written, and the check still fails.
rm -rf "$reports"
"$script" check sarif.tsv >/dev/null 2>&1 && fail "check accepted a new use"
[ ! -e "$reports" ] || fail "a check without KRUSTY_TEST_REPORTS wrote reports"

if [ "$failures" -ne 0 ]; then
    echo "$failures legacy-ratchet test(s) failed" >&2
    exit 1
fi
echo "legacy-ratchet tests passed"
