#!/usr/bin/env bash
# Ratchet the legacy surface that the resolution-engine migration deletes.
#
# legacy-baseline.tsv lists one measured quantity per row: <count> TAB <kind> TAB <subject>.
#
#   uses   <identifier>  whole-word occurrences of the identifier in tracked src/ files
#   fns    <prefix>      `fn` definitions in tracked src/ files whose name starts with the prefix
#   lines  <pathspec>    lines of the tracked files the git pathspec matches
#   matches <regex> TAB <pathspec> [TAB <pathspec>...]
#                        occurrences of the extended regex in non-test tracked files the
#                        pathspecs match
#   files  <regex> TAB <pathspec> [TAB <pathspec>...]
#                        non-test tracked files the pathspecs match that contain the regex
#   fields <file> TAB <struct>
#                        fields of `struct <name> {` in the tracked file: lines at one indent
#                        level of the struct body that read `[pub[(..)]] name:`
#
# `matches` and `files` skip test files (`tests.rs`, `*_tests.rs`, anything under a `tests/`
# directory); a `#[cfg(test)]` module inside a production file still counts.
#
# Lines starting with `#` and blank lines are kept as they are.
#
#   legacy-ratchet.sh check    fail when a row measures above its baseline count
#   legacy-ratchet.sh tighten  lower each row's count to its current measurement
#   legacy-ratchet.sh measure  print the baseline rows with their current measurements
#
# A count may only go down. `tighten` never raises one: a row that has to grow is edited by hand,
# so the increase is visible in review. Measurements read the working tree of tracked files, so a
# new file counts once it is added to the index.
set -euo pipefail

usage() {
    echo "usage: $0 check|tighten|measure [baseline]" >&2
    exit 2
}

mode=${1:-}
baseline=${2:-legacy-baseline.tsv}
case "$mode" in
check | tighten | measure) ;;
*) usage ;;
esac
[ -f "$baseline" ] || {
    echo "legacy-ratchet: missing $baseline" >&2
    exit 1
}

# Print the matches of one `git grep`. Exit status 1 is git grep's "no match", an empty
# inventory; any other failure (not a repository, an unreadable index, a bad pathspec) is an error
# and never a count, so neither `check` nor `tighten` can accept or publish it.
inventory() {
    local matches status=0
    matches=$(git grep "$@") || status=$?
    case "$status" in
    0) printf '%s\n' "$matches" ;;
    1) ;;
    *)
        echo "legacy-ratchet: git grep $* failed with status $status" >&2
        return 1
        ;;
    esac
}

# Test files that `matches` and `files` rows leave out of the measurement.
test_excludes=(':(exclude)**/tests.rs' ':(exclude)**/*_tests.rs' ':(exclude)**/tests/**')

# Split a `<regex> TAB <pathspec>...` subject into `pattern` and `pathspecs`.
split_subject() {
    local fields
    IFS=$'\t' read -r -a fields <<<"$1"
    if [ "${#fields[@]}" -lt 2 ]; then
        echo "legacy-ratchet: row needs '<regex> TAB <pathspec>': $1" >&2
        return 1
    fi
    pattern=${fields[0]}
    pathspecs=("${fields[@]:1}")
}

measure() {
    local kind=$1 subject=$2 pattern pathspecs
    case "$kind" in
    matches)
        split_subject "$subject" || return 1
        inventory -h -o -E -e "$pattern" -- "${pathspecs[@]}" "${test_excludes[@]}" | wc -l | tr -d ' '
        ;;
    files)
        split_subject "$subject" || return 1
        inventory -l -E -e "$pattern" -- "${pathspecs[@]}" "${test_excludes[@]}" | wc -l | tr -d ' '
        ;;
    fields)
        split_subject "$subject" || return 1
        git ls-files --error-unmatch -- "$pattern" >/dev/null || return 1
        local count
        count=$(awk -v name="${pathspecs[0]}" '
            index($0, "struct " name " {") && /^(pub(\([a-z]+\))? )?struct / { inside = 1; next }
            inside && /^\}/ { exit }
            inside && /^    (pub(\([a-z]+\))? )?[A-Za-z_][A-Za-z0-9_]*:/ { n++ }
            END { print n + 0 }' "$pattern")
        if [ "$count" -eq 0 ]; then
            echo "legacy-ratchet: no fields found for struct ${pathspecs[0]} in $pattern" >&2
            return 1
        fi
        printf '%s\n' "$count"
        ;;
    uses)
        inventory -h -o -w -F -e "$subject" -- src | wc -l | tr -d ' '
        ;;
    fns)
        inventory -h -o -E -e "(^|[^[:alnum:]_])fn ${subject}[A-Za-z0-9_]*" -- src | wc -l | tr -d ' '
        ;;
    lines)
        inventory -h -c -e '' -- "$subject" | awk '{ total += $1 } END { print total + 0 }'
        ;;
    *)
        echo "legacy-ratchet: unknown kind '$kind' in $baseline" >&2
        return 1
        ;;
    esac
}

# With KRUSTY_TEST_REPORTS, the rows above their baseline as a SARIF report, each at its row of the
# baseline file. Like scripts/sarif-report.sh it never fails the check: the log already has the rows.
sarif_report() {
    [ -n "${KRUSTY_TEST_REPORTS:-}" ] || return 0
    local sarif="$KRUSTY_TEST_REPORTS/legacy-ratchet.sarif"
    mkdir -p "$KRUSTY_TEST_REPORTS" &&
        jq -n --rawfile rows "$above" --arg uri "$baseline" '{
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json", version: "2.1.0",
            runs: [{tool: {driver: {name: "legacy-ratchet", informationUri: "https://github.com/qnox/krusty/blob/master/scripts/legacy-ratchet.sh",
                    rules: [{id: "legacy-ratchet", shortDescription: {text: "A legacy surface row measures above its baseline"}}]}},
                results: [$rows | split("\n")[] | select(. != "") | split("\t") | {
                    ruleId: "legacy-ratchet", level: "error", message: {text: (.[1:] | join("\t"))},
                    locations: [{physicalLocation: {artifactLocation: {uri: $uri}, region: {startLine: (.[0] | tonumber)}}}]}]}]
        }' >"$sarif.part" && mv "$sarif.part" "$sarif" ||
        { rm -f "$sarif.part"; echo "legacy-ratchet: could not write the SARIF report" >&2; }
}

fail=0
row=0
output=$(mktemp)
above=$(mktemp)
trap 'rm -f "$output" "$above"' EXIT
while IFS= read -r line || [ -n "$line" ]; do
    row=$((row + 1))
    if [ -z "$line" ] || [ "${line#\#}" != "$line" ]; then
        printf '%s\n' "$line" >>"$output"
        continue
    fi
    IFS=$'\t' read -r allowed kind subject <<<"$line"
    if ! [[ "$allowed" =~ ^[0-9]+$ ]] || [ -z "${kind:-}" ] || [ -z "${subject:-}" ]; then
        echo "legacy-ratchet: malformed row in $baseline: $line" >&2
        exit 1
    fi
    if ! current=$(measure "$kind" "$subject"); then
        echo "legacy-ratchet: could not measure $kind $subject; $baseline is unchanged" >&2
        exit 1
    fi
    case "$mode" in
    check)
        if [ "$current" -gt "$allowed" ]; then
            message="legacy-ratchet: $kind $subject is $current, above the $allowed allowed."
            echo "$message" >&2
            printf '%s\t%s\n' "$row" "$message" >>"$above"
            fail=1
        elif [ "$current" -lt "$allowed" ]; then
            echo "legacy-ratchet: $kind $subject is $current, below the $allowed allowed; run 'just legacy-baseline' to lock it in."
        fi
        ;;
    tighten)
        if [ "$current" -lt "$allowed" ]; then
            allowed=$current
        fi
        printf '%s\t%s\t%s\n' "$allowed" "$kind" "$subject" >>"$output"
        ;;
    measure)
        printf '%s\t%s\t%s\n' "$current" "$kind" "$subject"
        ;;
    esac
done <"$baseline"

case "$mode" in
check)
    if [ "$fail" -ne 0 ]; then
        sarif_report
        cat >&2 <<'EOF'
legacy-ratchet: the legacy surface grew. Route the change through the shared path, or delete the
path it patches, instead of adding to a duplicate (AGENTS.md, "Phase ownership").
EOF
        exit 1
    fi
    echo "legacy-ratchet: no row above its baseline"
    ;;
tighten)
    cp "$output" "$baseline"
    echo "legacy-ratchet: tightened $baseline"
    ;;
esac
