#!/usr/bin/env bash
# The downloads the lib tests need and do not provision themselves, fetched before they run so an
# empty cache (a fresh checkout, or a sandbox restarted with its caches gone) cannot look like a
# test failure. scripts/smoke.sh runs it before its lib-test step.
#
#   scripts/smoke-provision.sh <krusty-lib-test-binary> [kotlin-version]
#
# Two sources, both resolved by the code the tests call, never by a list kept here:
#   1. scripts/provision-plugin-jars.sh: every jar and KLIB runtime the plugin corpus descriptors
#      (src/plugins/*/boxes/corpus.txt) name;
#   2. the krusty lib test binary's ignored `toolchain::tests::provision_lib_test_downloads`, which
#      resolves the coroutines runtime and the target stdlib KLIBs through `crate::toolchain`.
# A cached artifact is not fetched again, so a warm cache costs two process starts and prints nothing.
#
# A download that fails is an environment problem, not a test failure: each is reported as
#   smoke: environment: could not download <artifact> (<reason>); lib tests that need it will fail
# and the script exits 1 after trying everything. The caller decides what that means; smoke.sh keeps
# going so the lib tests that do not need the download still run and a real failure still shows.
#
# KRUSTY_SMOKE_PROVISION=0 skips the step (a host that provisions its caches another way);
# KRUSTY_SMOKE_PROVISION_TIMEOUT_SECONDS bounds each of the two sources (default 3600).
set -uo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lib_bin="${1:?usage: smoke-provision.sh <krusty-lib-test-binary> [kotlin-version]}"
version="${2:-}"
source "$script_dir/test-deadline.sh"

[ "${KRUSTY_SMOKE_PROVISION:-1}" != 0 ] || exit 0
timeout="${KRUSTY_SMOKE_PROVISION_TIMEOUT_SECONDS:-3600}"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
failed=0

environment() { # <artifact> <reason>
  printf 'smoke: environment: could not download %s (%s); lib tests that need it will fail\n' "$1" "$2" >&2
  failed=1
}

# The descriptor-declared jars and KLIBs. The script prints `cannot fetch <url>` per failure.
run_with_deadline "$timeout" "$script_dir/provision-plugin-jars.sh" ${version:+"$version"} >"$log" 2>&1
code=$?
if [ "$code" = 124 ]; then
  # The deadline terminates a transfer in flight, whose `cannot fetch` line is a symptom of the
  # kill, not of the repository: report the deadline once and name no artifact it did not answer.
  environment "the plugin corpus jars" "scripts/provision-plugin-jars.sh did not finish within ${timeout}s; a rerun continues from the cache"
elif [ "$code" != 0 ]; then
  reported=0
  while IFS= read -r url; do
    environment "${url##*/} at $url" "$(grep -a -F "$url answered" "$log" | tail -n 1 | sed 's/.* answered /status /' | grep . || echo 'no answer')"
    reported=1
  done < <(sed -n 's/^cannot fetch //p' "$log")
  if [ "$reported" = 0 ]; then
    environment "the plugin corpus jars" "scripts/provision-plugin-jars.sh failed: $(tail -n 3 "$log" | tr '\n' ' ')"
  fi
fi

# The coroutines runtime and the stdlib KLIBs: one line of the test's panic message per failure.
run_with_deadline "$timeout" "$lib_bin" -q --ignored --exact \
  toolchain::tests::provision_lib_test_downloads >"$log" 2>&1
code=$?
if [ "$code" = 124 ]; then
  environment "the lib test downloads" "the provisioning test did not finish within ${timeout}s; a rerun continues from the cache"
elif [ "$code" != 0 ]; then
  reported=0
  while IFS= read -r line; do
    detail="${line#environment: could not download }"
    detail="${detail%)}"
    environment "${detail%% (*}" "${detail#* (}"
    reported=1
  done < <(grep -a '^environment: could not download .* (.*)$' "$log")
  if [ "$reported" = 0 ]; then
    environment "the lib test downloads" "the provisioning test failed: $(tail -n 3 "$log" | tr '\n' ' ')"
  fi
fi
exit "$failed"
