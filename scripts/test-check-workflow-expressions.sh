#!/usr/bin/env bash
# Exercise scripts/check-workflow-expressions.sh: GitHub refuses a whole workflow, before any job
# starts, when a status function (success(), failure(), cancelled(), always()) is used outside `if:`.
set -euo pipefail
unset KRUSTY_TEST_REPORTS

here="$(cd "$(dirname "$0")" && pwd)"
fixture="$(mktemp -d)"
trap 'rm -rf "$fixture"' EXIT
failures=0
check() { # <expected exit> <name>; the workflow is on stdin
  local want="$1" name="$2" got=0
  rm -rf "$fixture/repo" && mkdir -p "$fixture/repo/.github/workflows" "$fixture/repo/scripts"
  cp "$here/check-workflow-expressions.sh" "$here/report-sarif.sh" "$fixture/repo/scripts/"
  cat >"$fixture/repo/.github/workflows/ci.yml"
  (cd "$fixture/repo" && bash scripts/check-workflow-expressions.sh >/dev/null 2>&1) || got=$?
  [ "$got" = "$want" ] || { echo "FAIL: $name exited $got, expected $want" >&2; failures=$((failures + 1)); }
}
check 1 "cancelled() in a step's env" <<'YML'
jobs:
  a:
    steps:
      - name: summary
        if: always()
        env:
          RUN_CANCELLED: ${{ cancelled() }}
        run: true
YML
check 1 "failure() in a with: input" <<'YML'
jobs:
  a:
    steps:
      - uses: ./x
        with:
          failed: ${{ failure() && 'yes' }}
YML
check 0 "status functions in single-line and folded if:" <<'YML'
jobs:
  a:
    if: ${{ !cancelled() }}
    steps:
      - name: one
        if: always() && hashFiles('x') != ''
        env:
          RUN_CANCELLED: ${{ job.status == 'cancelled' }}
        run: echo "cancelled() is only text here"
      - name: two
        if: >-
          !cancelled()
          && failure()
        run: true
YML
check 1 "a key after a folded if: is outside it again" <<'YML'
jobs:
  a:
    steps:
      - name: two
        if: >-
          !cancelled()
        env:
          X: ${{ success() }}
        run: true
YML
# The workflows of this repository pass.
(cd "$here/.." && bash scripts/check-workflow-expressions.sh >/dev/null 2>&1) ||
  { echo "FAIL: the repository's workflows are rejected" >&2; failures=$((failures + 1)); }
# A finding is reported as SARIF at its line.
rm -rf "$fixture/repo" && mkdir -p "$fixture/repo/.github/workflows" "$fixture/repo/scripts"
cp "$here/check-workflow-expressions.sh" "$here/report-sarif.sh" "$fixture/repo/scripts/"
printf 'jobs:\n  a:\n    steps:\n      - env:\n          X: ${{ cancelled() }}\n        run: true\n' >"$fixture/repo/.github/workflows/ci.yml"
(cd "$fixture/repo" && KRUSTY_TEST_REPORTS="$fixture/r" bash scripts/check-workflow-expressions.sh >/dev/null 2>&1) || true
jq -e '.runs[0].results[0] | (.locations[0].physicalLocation.artifactLocation.uri == ".github/workflows/ci.yml") and (.locations[0].physicalLocation.region.startLine == 5)' "$fixture"/r/*.sarif >/dev/null 2>&1 ||
  { echo "FAIL: no SARIF result at .github/workflows/ci.yml:5" >&2; failures=$((failures + 1)); }
if [ "$failures" -ne 0 ]; then
  echo "$failures workflow-expressions test(s) failed" >&2
  exit 1
fi
echo "workflow-expressions tests passed"
