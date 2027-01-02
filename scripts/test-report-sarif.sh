#!/usr/bin/env bash
# Exercise scripts/report-sarif.sh: each call adds one result to <check>.sarif under
# KRUSTY_TEST_REPORTS; without the variable it writes nothing; it never fails its caller.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

script="$(cd "$(dirname "$0")" && pwd)/report-sarif.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

bash "$script" pins "no variable" || fail "it failed without KRUSTY_TEST_REPORTS"
[ -z "$(ls -A "$fixture")" ] || fail "it wrote a report without KRUSTY_TEST_REPORTS"

export KRUSTY_TEST_REPORTS="$fixture/reports"
bash "$script" pins 'action not pinned: uses: "x@v1"' .github/workflows/ci.yml 12 || fail "the first result failed"
bash "$script" pins $'two lines\nof message' scripts/binary-files.allowlist || fail "the second result failed"
bash "$script" pins "no place" || fail "a result without a file failed"
got=$(jq -r '.version, .runs[0].tool.driver.name, (.runs[0].results | length),
  (.runs[0].results[] | [.ruleId, .level, .message.text, (.locations[0].physicalLocation.artifactLocation.uri // "-"),
   (.locations[0].physicalLocation.region.startLine // "-" | tostring)] | join("|"))' "$KRUSTY_TEST_REPORTS/pins.sarif")
want=$'2.1.0\npins\n3\npins|error|action not pinned: uses: "x@v1"|.github/workflows/ci.yml|12\npins|error|two lines\nof message|scripts/binary-files.allowlist|-\npins|error|no place|-|-'
[ "$got" = "$want" ] || fail "report: expected '$want', got '$got'"

# A report it cannot read or write costs the caller nothing.
echo 'not json' >"$KRUSTY_TEST_REPORTS/broken.sarif"
bash "$script" broken "x" 2>/dev/null || fail "it failed on an unreadable report"
KRUSTY_TEST_REPORTS=/dev/null/nowhere bash "$script" pins "x" 2>/dev/null || fail "it failed on an unwritable directory"

if [ "$failures" -ne 0 ]; then
  echo "$failures report-sarif test(s) failed" >&2
  exit 1
fi
echo "report-sarif tests passed"
