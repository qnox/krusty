#!/usr/bin/env bash
# Exercise scripts/run-jvm-build.sh with a stand-in build and a stand-in errorformat, which writes the
# lines it was given. The real converter also runs when it is installed.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/run-jvm-build.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
fail() { echo "FAIL: $1" >&2; exit 1; }
real="$(command -v errorformat || true)"
unset KRUSTY_TEST_REPORTS
mkdir "$fixture/bin"
printf '#!/bin/sh\ncat\n' >"$fixture/bin/errorformat"
cat >"$fixture/build" <<'EOF'
#!/bin/sh
echo '> Task :compileKotlin FAILED'
echo 'w: file:///w/src/A.kt:1:1 unused'
echo "e: file:///w/src/A.kt:4:2 Unresolved reference 'x'." >&2
echo "e: file:///w/src/A.kt:4:2 Unresolved reference 'x'." >&2
echo '/w/src/B.java:3: error: cannot find symbol'
echo '[ERROR] /w/src/C.java:[7,9] cannot find symbol'
echo '[ERROR] Failed to execute goal'
exit "$1"
EOF
chmod +x "$fixture/bin/errorformat" "$fixture/build"

status=0
PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" bash "$script" plugin "$fixture/build" 7 >"$fixture/out" || status=$?
[ "$status" -eq 7 ] || fail "a failed build ended with $status"
[ "$(wc -l <"$fixture/out")" -eq 7 ] || fail "the build's output changed:"$'\n'"$(cat "$fixture/out")"
[ "$(LC_ALL=C sort "$fixture/reports/plugin.sarif")" = "/w/src/B.java:3: error: cannot find symbol
[ERROR] /w/src/C.java:[7,9] cannot find symbol
e: file:///w/src/A.kt:4:2 Unresolved reference 'x'." ] \
  || fail "the errors to convert are:"$'\n'"$(cat "$fixture/reports/plugin.sarif")"

rm -r "$fixture/reports"
PATH="$fixture/bin:$PATH" KRUSTY_TEST_REPORTS="$fixture/reports" bash "$script" plugin "$fixture/build" 0 >/dev/null \
  || fail "a passing build failed"
[ ! -e "$fixture/reports" ] || fail "a passing build left a report"
status=0
bash "$script" plugin "$fixture/build" 7 >/dev/null 2>&1 || status=$?
[ "$status" -eq 7 ] || fail "a build without reports ended with $status"

if [ -n "$real" ]; then
  KRUSTY_TEST_REPORTS="$fixture/reports" bash "$script" plugin "$fixture/build" 7 >/dev/null || true
  [ "$(jq -r '.runs[0] | .tool.driver.name, (.results[] | [.level, (.locations[0].physicalLocation.region | .startLine, .startColumn // 0), .message.text] | join(" "))' "$fixture/reports/plugin.sarif" | LC_ALL=C sort)" = "error 3 0 cannot find symbol
error 4 2 Unresolved reference 'x'.
error 7 9 cannot find symbol
plugin" ] || fail "errorformat wrote:"$'\n'"$(cat "$fixture/reports/plugin.sarif")"
fi
echo "run-jvm-build: ok"
