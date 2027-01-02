#!/usr/bin/env bash
# Exercise scripts/fmt-sarif.sh: rustfmt's check output passes through unchanged, and each "Diff in"
# block becomes one SARIF result at that file and line.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

here="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }
root=$(cd "$here/.." && pwd)
printf 'Diff in %s/tests/a_e2e.rs:91:\n     fn a() {\n-    let x=1;\n+    let x = 1;\n Diff in %s/src/lib.rs:7:\n-a\n+b\n' "$root" "$root" >"$fixture/check.txt"
KRUSTY_TEST_REPORTS="$fixture/r" bash "$here/fmt-sarif.sh" <"$fixture/check.txt" >"$fixture/out.txt" || fail "it failed"
cmp -s "$fixture/check.txt" "$fixture/out.txt" || fail "the check's output changed"
got=$(jq -r '.runs[0].results[] | [.message.text, .locations[0].physicalLocation.artifactLocation.uri,
  (.locations[0].physicalLocation.region.startLine | tostring)] | join("|")' "$fixture/r/fmt-check.sarif" 2>&1)
want="tests/a_e2e.rs:91 is not formatted as rustfmt formats it; run 'just fmt'|tests/a_e2e.rs|91"
[ "$got" = "$want" ] || fail "SARIF: expected '$want', got '$got'"
# Clean output writes no report; without the variable none either.
printf '' | KRUSTY_TEST_REPORTS="$fixture/r2" bash "$here/fmt-sarif.sh" >/dev/null || fail "it failed on no output"
[ ! -e "$fixture/r2" ] || fail "clean output wrote a report"
bash "$here/fmt-sarif.sh" <"$fixture/check.txt" >/dev/null || fail "it failed without KRUSTY_TEST_REPORTS"
if [ "$failures" -ne 0 ]; then
  echo "$failures fmt-sarif test(s) failed" >&2
  exit 1
fi
echo "fmt-sarif tests passed"
