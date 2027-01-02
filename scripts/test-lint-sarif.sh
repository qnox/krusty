#!/usr/bin/env bash
# The print-only lint checks also leave SARIF results when KRUSTY_TEST_REPORTS is set, and fail or
# pass exactly as without it (scripts/report-sarif.sh).
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

here="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }
results() { jq -r '.runs[0].results[] | [.message.text, (.locations[0].physicalLocation.artifactLocation.uri // "-"),
  (.locations[0].physicalLocation.region.startLine // "-" | tostring)] | join("|")' "$1" 2>/dev/null; }

# attribution: one result per finding, the exit code unchanged.
printf 'A fix\n\nGenerated with [Claude Code](https://example.invalid)\n' >"$fixture/body.md"
KRUSTY_TEST_REPORTS="$fixture/r1" bash "$here/check-attribution.sh" --text "$fixture/body.md" "PR body" 2>/dev/null && fail "attribution accepted the text"
[[ "$(results "$fixture/r1/attribution.sarif")" == "attribution: PR body mentions an AI tool:"$'\n'*"Generated with"* ]] ||
  fail "attribution SARIF: '$(results "$fixture/r1/attribution.sarif")'"

# cache writers: an unlisted writer is a result at the list file.
mkdir -p "$fixture/wf"
printf 'jobs:\n  build:\n    steps:\n      - name: save\n        uses: actions/cache/save@0123456789012345678901234567890123456789\n' >"$fixture/wf/ci.yml"
: >"$fixture/list.txt"
KRUSTY_TEST_REPORTS="$fixture/r2" bash "$here/check-cache-writers.sh" "$fixture/wf" "$fixture/list.txt" 2>/dev/null &&
  fail "cache-writers accepted an unlisted writer"
want="unlisted cache writer: ci.yml | build | actions/cache/save | save|$fixture/list.txt|-"
[ "$(results "$fixture/r2/cache-writers.sarif")" = "$want" ] || fail "cache-writers SARIF: '$(results "$fixture/r2/cache-writers.sarif")'"
printf 'ci.yml | build | actions/cache/save | save\n' >"$fixture/list.txt"
KRUSTY_TEST_REPORTS="$fixture/r3" bash "$here/check-cache-writers.sh" "$fixture/wf" "$fixture/list.txt" || fail "cache-writers rejected a listed writer"
[ ! -e "$fixture/r3" ] || fail "a passing cache-writers check wrote a report"

# workflow pins: an unpinned action is a result at its line, in a stand-in checkout.
mkdir -p "$fixture/repo/scripts" "$fixture/repo/.github/workflows"
cp "$here/check-workflow-pins.sh" "$here/report-sarif.sh" "$fixture/repo/scripts/"
printf 'jobs:\n  a:\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./local\n' >"$fixture/repo/.github/workflows/ci.yml"
(cd "$fixture/repo" && KRUSTY_TEST_REPORTS="$fixture/r4" bash scripts/check-workflow-pins.sh actions >/dev/null 2>&1) &&
  fail "workflow pins accepted an unpinned action"
want="an action not pinned to a full commit SHA: - uses: actions/checkout@v4|.github/workflows/ci.yml|4"
[ "$(results "$fixture/r4/action-pins.sarif")" = "$want" ] || fail "action-pins SARIF: '$(results "$fixture/r4/action-pins.sarif")'"
printf 'jobs:\n  a:\n    steps:\n      - uses: actions/setup-java@0123456789012345678901234567890123456789\n        with:\n          java-version: 21\n' >"$fixture/repo/.github/workflows/ci.yml"
(cd "$fixture/repo" && KRUSTY_TEST_REPORTS="$fixture/r5" bash scripts/check-workflow-pins.sh jdks >/dev/null 2>&1) &&
  fail "workflow pins accepted a bare JDK major"
want="a JDK not named by its exact build: java-version: 21|.github/workflows/ci.yml|6"
[ "$(results "$fixture/r5/jdk-pins.sarif")" = "$want" ] || fail "jdk-pins SARIF: '$(results "$fixture/r5/jdk-pins.sarif")'"

if [ "$failures" -ne 0 ]; then
  echo "$failures lint-sarif test(s) failed" >&2
  exit 1
fi
echo "lint-sarif tests passed"
