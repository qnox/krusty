#!/usr/bin/env bash
# Exercise scripts/check-cache-writers.sh on fixture workflows: a listed writer passes, an unlisted
# or removed one fails with its exact name.
set -euo pipefail
# The fixtures' findings are not the job's: none of them goes into its reports.
unset KRUSTY_TEST_REPORTS

script=$(cd "$(dirname "$0")" && pwd)/check-cache-writers.sh
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/workflows"

cat > "$fixture/workflows/nightly.yml" <<'YML'
name: nightly
jobs:
  corpus:
    steps:
      - uses: actions/checkout@0000000000000000000000000000000000000000
      - name: save the project's downloads
        if: github.ref == 'refs/heads/master'
        uses: actions/cache/save@0000000000000000000000000000000000000000
        with:
          path: ~/.gradle
          key: gradle-${{ github.run_id }}
      - name: restore only
        uses: actions/cache/restore@0000000000000000000000000000000000000000
        with:
          path: ~/.gradle
          key: gradle
YML
listed="nightly.yml | corpus | actions/cache/save | save the project's downloads"

expect() { # expect <status> <expected stderr> <list contents>
  local status=$1 message=$2 out code=0
  printf '%s\n' "$3" > "$fixture/list.txt"
  out=$("$script" "$fixture/workflows" "$fixture/list.txt" 2>&1) || code=$?
  [ "$code" = "$status" ] || { echo "expected status $status, got $code: $out" >&2; exit 1; }
  [ "$out" = "$message" ] || { printf 'expected:\n%s\ngot:\n%s\n' "$message" "$out" >&2; exit 1; }
}

hint="add or remove the line in $(realpath --relative-to="$PWD" "$fixture/list.txt"), stating the size of what it saves and the refs that may save it"
expect 0 "" "$listed  # master, 700 MB"
expect 1 "unlisted cache writer: $listed
$hint" "# nothing agreed"
expect 1 "listed cache writer no longer exists: nightly.yml | corpus | actions/cache/save | another step
$hint" "$listed
nightly.yml | corpus | actions/cache/save | another step"
echo "check-cache-writers: ok"
