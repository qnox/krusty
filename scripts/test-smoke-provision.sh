#!/usr/bin/env bash
# Offline test of scripts/smoke-provision.sh and of where scripts/smoke.sh runs it: stand-ins for the
# plugin-jar script and the lib test binary replace the downloads.
set -euo pipefail

while IFS= read -r variable; do
    unset "$variable"
done < <(compgen -e | grep '^KRUSTY_SMOKE_' || true)

source_scripts="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/scripts"
cp "$source_scripts/smoke-provision.sh" "$source_scripts/test-deadline.sh" "$fixture/scripts/"

failures=0
fail() {
    echo "FAIL: $*" >&2
    failures=$((failures + 1))
}

# The plugin-jar script: fails with `cannot fetch <url>` for the URL in STUB_JARS_FAIL, and records
# every run so a warm cache can be told from a download.
cat >"$fixture/scripts/provision-plugin-jars.sh" <<'STUB'
#!/usr/bin/env bash
echo "jars $*" >>"$STUB_LOG"
if [ -n "${STUB_JARS_FAIL:-}" ]; then
  echo "$STUB_JARS_FAIL answered 429" >&2
  echo "cannot fetch $STUB_JARS_FAIL" >&2
  exit 1
fi
STUB
# The lib test binary: it must be asked for exactly the ignored provisioning test.
cat >"$fixture/lib-test" <<'STUB'
#!/usr/bin/env bash
echo "lib $*" >>"$STUB_LOG"
[ "$*" = "-q --ignored --exact toolchain::tests::provision_lib_test_downloads" ] || exit 99
if [ -n "${STUB_LIB_FAIL:-}" ]; then
  echo "running 1 test"
  echo "thread 'toolchain::tests::provision_lib_test_downloads' panicked at src/toolchain.rs:1:1:"
  echo
  echo "environment: could not download $STUB_LIB_FAIL"
  exit 101
fi
STUB
chmod +x "$fixture/scripts/provision-plugin-jars.sh" "$fixture/lib-test"
export STUB_LOG="$fixture/log"
run() { # runs the step; its stderr is in $fixture/out, its status in $status
    : >"$STUB_LOG"
    status=0
    bash "$fixture/scripts/smoke-provision.sh" "$fixture/lib-test" 2.4.21 >"$fixture/out" 2>&1 || status=$?
}

run
[ "$status" = 0 ] || fail "a warm cache: expected status 0, got $status"
[ ! -s "$fixture/out" ] || fail "a warm cache prints nothing, got: $(cat "$fixture/out")"
[ "$(cat "$STUB_LOG")" = "jars 2.4.21
lib -q --ignored --exact toolchain::tests::provision_lib_test_downloads" ] \
    || fail "both sources run once, in order: $(cat "$STUB_LOG")"

STUB_JARS_FAIL=https://repo1.maven.org/maven2/org/jetbrains/atomicfu/1.0/atomicfu-1.0.jar run
[ "$status" = 1 ] || fail "a failed jar download: expected status 1, got $status"
expected="smoke: environment: could not download atomicfu-1.0.jar at https://repo1.maven.org/maven2/org/jetbrains/atomicfu/1.0/atomicfu-1.0.jar (status 429); lib tests that need it will fail"
[ "$(cat "$fixture/out")" = "$expected" ] || fail "a failed jar download: expected '$expected', got '$(cat "$fixture/out")'"
grep -q '^lib ' "$STUB_LOG" || fail "a failed jar download must not stop the lib test downloads"

STUB_LIB_FAIL='the WasmWasi stdlib KLIB (https://repo1.maven.org/maven2/kotlin-stdlib-wasm-wasi.klib answered 503)
environment: could not download kotlinx-coroutines-core-jvm (deadline)' run
[ "$status" = 1 ] || fail "a failed lib test download: expected status 1, got $status"
expected="smoke: environment: could not download the WasmWasi stdlib KLIB (https://repo1.maven.org/maven2/kotlin-stdlib-wasm-wasi.klib answered 503); lib tests that need it will fail
smoke: environment: could not download kotlinx-coroutines-core-jvm (deadline); lib tests that need it will fail"
# The first failure's reason is the parenthesised text, so the artifact is what precedes it.
[ "$(cat "$fixture/out")" = "$expected" ] || fail "a failed lib test download: expected '$expected', got '$(cat "$fixture/out")'"

# An unreadable failure of the provisioning test is still reported as environment, not swallowed.
cat >"$fixture/lib-test" <<'STUB'
#!/usr/bin/env bash
echo "error: no such test"
exit 101
STUB
run
[ "$status" = 1 ] || fail "an unrecognised failure: expected status 1, got $status"
grep -q '^smoke: environment: could not download the lib test downloads (the provisioning test failed: error: no such test' "$fixture/out" \
    || fail "an unrecognised failure is named: $(cat "$fixture/out")"

# A deadline is reported once, naming the step, not as artifacts the killed transfer failed to fetch.
cat >"$fixture/scripts/provision-plugin-jars.sh" <<'STUB'
#!/usr/bin/env bash
echo "cannot fetch https://repo.example/killed.jar" >&2
sleep 30
STUB
cat >"$fixture/lib-test" <<'STUB'
#!/usr/bin/env bash
STUB
KRUSTY_SMOKE_PROVISION_TIMEOUT_SECONDS=1 run
[ "$status" = 1 ] || fail "a deadline: expected status 1, got $status"
[ "$(cat "$fixture/out")" = "smoke: environment: could not download the plugin corpus jars (scripts/provision-plugin-jars.sh did not finish within 1s; a rerun continues from the cache); lib tests that need it will fail" ] \
    || fail "a deadline is reported once: $(cat "$fixture/out")"

KRUSTY_SMOKE_PROVISION=0 run
[ "$status" = 0 ] && [ ! -s "$STUB_LOG" ] || fail "KRUSTY_SMOKE_PROVISION=0 runs nothing"

# smoke.sh runs the step after the build and before the lib tests, and does not stop on its failure.
provision_line=$(grep -n '^scripts/smoke-provision.sh' "$source_scripts/smoke.sh" | head -n 1 | cut -d: -f1)
lib_line=$(grep -n '^step "lib tests"' "$source_scripts/smoke.sh" | head -n 1 | cut -d: -f1)
build_line=$(grep -n '^step "building test binaries' "$source_scripts/smoke.sh" | head -n 1 | cut -d: -f1)
[ -n "$provision_line" ] && [ -n "$lib_line" ] && [ -n "$build_line" ] \
    || fail "smoke.sh no longer runs scripts/smoke-provision.sh, builds, or runs the lib tests where this test looks"
[ "$build_line" -lt "$provision_line" ] && [ "$provision_line" -lt "$lib_line" ] \
    || fail "the download step must run after the build ($build_line) and before the lib tests ($lib_line), not at $provision_line"
grep -q 'smoke-provision.sh.* || provision_failed=1' "$source_scripts/smoke.sh" \
    || fail "smoke.sh must continue to the lib tests when the download step fails"

[ "$failures" -eq 0 ] || exit 1
echo "smoke provisioning tests passed"
