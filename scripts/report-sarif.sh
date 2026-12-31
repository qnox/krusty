#!/usr/bin/env bash
# Add one finding of a check to its SARIF report, when reports are asked for.
#
#   scripts/report-sarif.sh <check> <message> [file [line]]
#
# With KRUSTY_TEST_REPORTS=<directory> the finding becomes a result of `<directory>/<check>.sarif`
# (SARIF 2.1.0, one run, tool and rule named after the check), at <file> and <line> when given. A
# check that only prints what it rejected calls it once per finding, beside the line it prints.
#
# It never fails its caller: the report is an extra, and the log already has the finding.
set -uo pipefail

check="$1" message="$2" file="${3:-}" line="${4:-}"
[ -n "${KRUSTY_TEST_REPORTS:-}" ] || exit 0
report="$KRUSTY_TEST_REPORTS/$check.sarif"
mkdir -p "$KRUSTY_TEST_REPORTS" 2>/dev/null || { echo "report-sarif: cannot write $report" >&2; exit 0; }
next="$(mktemp)" || exit 0
empty='{"$schema": "https://json.schemastore.org/sarif-2.1.0.json", "version": "2.1.0", "runs": [{"tool": {"driver": {"name": $check, "rules": [{"id": $check}]}}, "results": []}]}'
# A report not written yet starts empty; the file appears only once a result is in it.
if { [ -s "$report" ] && cat "$report" || jq -n --arg check "$check" "$empty"; } 2>/dev/null | jq --arg check "$check" --arg message "$message" --arg file "$file" --arg line "$line" '
    .runs[0].results += [{ruleId: $check, level: "error", message: {text: $message}}
      + if $file == "" then {} else {locations: [{physicalLocation: ({artifactLocation: {uri: $file}}
          + if $line == "" then {} else {region: {startLine: ($line | tonumber)}} end)}]} end]' \
    >"$next" 2>/dev/null; then
  mv "$next" "$report"
else
  rm -f "$next"
  echo "report-sarif: could not add to $report" >&2
fi
exit 0
