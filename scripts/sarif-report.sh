#!/usr/bin/env bash
# Write rustc and clippy diagnostics as a SARIF report, when reports are asked for.
#
#   scripts/sarif-report.sh <name> <cargo messages> [findings]
#
# <cargo messages> is what cargo printed with `--message-format=json` (or a variant of it). With
# KRUSTY_TEST_REPORTS=<directory> clippy-sarif turns its errors into `<directory>/<name>.sarif`. A
# diagnostic of several targets counts once. With [findings], a file of `<file><TAB><message>` rows,
# the report holds the warnings those rows name instead: what a baseline check rejected.
#
# It never fails its caller: the report is an extra, and the log already has the diagnostics.
set -uo pipefail

name="$1" messages="$2" findings="${3:-/dev/null}"
[ -n "${KRUSTY_TEST_REPORTS:-}" ] || exit 0
if ! command -v clippy-sarif >/dev/null 2>&1; then
  echo "sarif-report: no SARIF report of $name: clippy-sarif is not installed" >&2
  exit 0
fi
selected="$(mktemp)"
trap 'rm -f "$selected"' EXIT
jq -c -n --rawfile findings "$findings" --argjson only "$([ "$#" -ge 3 ] && echo true || echo false)" '
  ($findings | split("\n") | map(select(. != "") | {(.): true}) | add // {}) as $rows
  | reduce (inputs | select(.reason == "compiler-message" and (.message.spans | length) > 0)
    | select(if $only then
        (.message.rendered | split("\n")[0] | capture("^(?<file>[^:]+):[0-9]+:[0-9]+: warning: (?<text>.*)$")
         | $rows["\(.file)\t\(.text)"]) // false
      else .message.level == "error" end)) as $line
    ({seen: {}, lines: []};
     ($line.message.rendered) as $key
     | if .seen[$key] then . else .seen[$key] = true | .lines += [$line] end)
  | .lines[]' "$messages" >"$selected" || exit 0
[ -s "$selected" ] || exit 0
mkdir -p "$KRUSTY_TEST_REPORTS"
clippy-sarif <"$selected" >"$KRUSTY_TEST_REPORTS/$name.sarif" \
  || echo "sarif-report: clippy-sarif could not convert the diagnostics of $name" >&2
exit 0
