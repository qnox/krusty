#!/usr/bin/env bash
# Exercise scripts/collect-reports.sh on a stand-in checkout: Gradle's reports are added under their
# project's name, and the package cache's token is in none of the files.
set -euo pipefail

fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/scripts" "$fixture/tools/api/build/test-results/test" "$fixture/reports"
cp "$(dirname "$0")/collect-reports.sh" "$fixture/scripts/"
echo '<testsuite name="Api"/>' >"$fixture/tools/api/build/test-results/test/TEST-Api.xml"
echo 'curl: https://cache:s3cr&amp;t@host/maven failed' >"$fixture/reports/e2e.xml"
echo '{"text": "https://cache:s3cr&t@host"}' >"$fixture/reports/clippy.sarif"
PACKAGE_CACHE_TOKEN='s3cr&t' KRUSTY_TEST_REPORTS="$fixture/reports" bash "$fixture/scripts/collect-reports.sh"
[ "$(cd "$fixture/reports" && cat api-TEST-Api.xml clippy.sarif e2e.xml)" = '<testsuite name="Api"/>
{"text": "https://cache:***@host"}
curl: https://cache:***@host/maven failed' ] || {
  echo "collect-reports left:" >&2
  tail -n +1 "$fixture"/reports/* >&2
  exit 1
}
echo "collect-reports: ok"
