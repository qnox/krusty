#!/usr/bin/env bash
# Finish the reports in KRUSTY_TEST_REPORTS before a CI job uploads them: add the JUnit reports
# Gradle and Maven wrote on their own, and take the package cache's token out. GitHub hides a secret
# only in logs, and a failed download prints the address with the token in it.
set -euo pipefail

mkdir -p "$KRUSTY_TEST_REPORTS"
root="$(cd "$(dirname "$0")/.." && pwd)"
while IFS= read -r report; do
  project="${report#"$root"/tools/}"
  cp "$report" "$KRUSTY_TEST_REPORTS/${project%%/*}-$(basename "$report")"
done < <(find "$root"/tools -path '*/node_modules' -prune -o \
  \( -path '*/build/test-results/*' -o -path '*/target/surefire-reports/*' \) -name 'TEST-*.xml' -print)
if [ -n "${PACKAGE_CACHE_TOKEN:-}" ]; then
  python3 -I - "$KRUSTY_TEST_REPORTS" <<'PY'
import html, json, os, pathlib, sys
token = os.environ["PACKAGE_CACHE_TOKEN"]
forms = {token, html.escape(token), json.dumps(token)[1:-1]}
for path in pathlib.Path(sys.argv[1]).rglob("*"):
    if path.is_file():
        text = path.read_bytes()
        clean = text
        for form in forms:
            clean = clean.replace(form.encode(), b"***")
        if clean != text:
            path.write_bytes(clean)
PY
fi
