#!/usr/bin/env bash
# Exercise scripts/drop-superseded-caches.sh against a stand-in `gh`: after one entry of a
# generation-keyed cache is known to be current, every generation of that cache on master created
# before it is deleted, and nothing is deleted when the current entry cannot be confirmed.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT

# The stand-in answers the listing from $fixture/listing (one `<id> <created_at> <key>` per line, already
# filtered as the API filters: by key prefix and ref) and records every other call.
mkdir -p "$fixture/bin"
cat > "$fixture/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$FIXTURE/calls"
case "$*" in
  *"-X DELETE"*) [ ! -e "$FIXTURE/delete-fails" ] ;;
  *"actions/caches?"*) [ ! -e "$FIXTURE/list-fails" ] && cat "$FIXTURE/listing" ;;
  *) echo "unexpected gh call: $*" >&2; exit 2 ;;
esac
GH
chmod +x "$fixture/bin/gh"

failures=0
# run <name> <expected deleted ids, space separated> <prefix> <keep>, with the listing on stdin.
run() {
    local name=$1 expected=$2 prefix=$3 keep=$4 deleted
    cat > "$fixture/listing"
    : > "$fixture/calls"
    FIXTURE=$fixture PATH="$fixture/bin:$PATH" REPO=o/r \
        bash "$repo/scripts/drop-superseded-caches.sh" "$prefix" "$keep" > "$fixture/out" 2>&1 || {
        echo "FAIL $name: exited with $?"; cat "$fixture/out"; failures=$((failures + 1)); return
    }
    deleted=$(sed -n 's|^api -X DELETE repos/o/r/actions/caches/\([0-9]*\)$|\1|p' "$fixture/calls" | xargs)
    if [[ $deleted != "$expected" ]]; then
        echo "FAIL $name: deleted '$deleted', expected '$expected'"
        cat "$fixture/out"
        failures=$((failures + 1))
    fi
}

run "every earlier generation is deleted" "11 13" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
12 2026-12-19T03:00:00Z box-references-2.5.0-300-1
13 2026-12-19T02:00:00Z box-references-2.5.0-200-2
L

# The other writer published while this job was merging: its generation was never restored here,
# so it holds recordings the current one lacks.
run "a generation created after the current one is kept" "11" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
12 2026-12-19T03:00:00Z box-references-2.5.0-300-1
13 2026-12-19T03:00:05Z box-references-2.5.0-250-1
L

run "the listing asks for master's entries under the prefix" "" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
12 2026-12-19T03:00:00Z box-references-2.5.0-300-1
L
grep -qx 'api --paginate repos/o/r/actions/caches?key=box-references-2.5.0-&ref=refs%2Fheads%2Fmaster&per_page=100 --jq .actions_caches\[\] | "\\(.id) \\(.created_at) \\(.key)"' "$fixture/calls" || {
    echo "FAIL listing call:"; cat "$fixture/calls"; failures=$((failures + 1))
}

run "nothing is deleted when the current entry is not listed" "" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
13 2026-12-19T02:00:00Z box-references-2.5.0-200-2
L

# The API matches a prefix, so a longer cache name that starts the same way is listed too.
run "another cache sharing the prefix is left alone" "11" recorded-bytes- recorded-bytes-300-1 <<'L'
11 2026-12-19T01:00:00Z recorded-bytes-100-1
12 2026-12-19T03:00:00Z recorded-bytes-300-1
14 2026-12-19T01:00:00Z recorded-bytes-conformance-2.5.0-100-1
15 2026-12-19T01:00:00Z recorded-bytes-100-1-e2e
L

run "no current entry means nothing to do" "" box-references-2.5.0- "" <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
L
[ ! -s "$fixture/calls" ] || { echo "FAIL: called gh without a current entry"; failures=$((failures + 1)); }

touch "$fixture/delete-fails"
run "a refused delete does not stop the others" "11 13" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
12 2026-12-19T03:00:00Z box-references-2.5.0-300-1
13 2026-12-19T02:00:00Z box-references-2.5.0-200-2
L
rm "$fixture/delete-fails"

touch "$fixture/list-fails"
run "a refused listing deletes nothing" "" box-references-2.5.0- box-references-2.5.0-300-1 <<'L'
11 2026-12-19T01:00:00Z box-references-2.5.0-100-1
L
rm "$fixture/list-fails"

if [[ $failures -ne 0 ]]; then
    echo "drop-superseded-caches: $failures failed"
    exit 1
fi
echo "drop-superseded-caches: all checks pass"
