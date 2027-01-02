#!/usr/bin/env bash
# Run krusty's own test suite, uninstrumented, in the `gate` profile with an unoptimized `krusty`:
# CI's merge gate.
#
# The binaries are the ones instrumented coverage measures (scripts/own-test-binaries.jq) except the
# product `e2e` target, which CI builds in build-tool-bins and runs in its own job; it is not built
# here at all. Coverage runs
# nightly (.github/workflows/coverage.yml). The compiler's unit binary is published as
# `compiler_unit_tests` in GITHUB_OUTPUT for the KLIB implementation ratchet, which runs it again.
set -euo pipefail
declare +x own_tests_github_output="${GITHUB_OUTPUT:-}"
unset GITHUB_OUTPUT
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."

# Deep compiler recursion needs more than libtest's default thread stack; see run-tests.sh.
export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}" # 128 MiB
source scripts/test-gate-defaults.sh
source scripts/test-deadline.sh
source scripts/phase-timing.sh
source scripts/quiet-test-binary.sh
phase_log_prefix=own-tests
PHASE_TIMING_LOG="$(mktemp)"
export PHASE_TIMING_LOG
trap 'phase_report || true' EXIT

test_threads="${KRUSTY_TEST_THREADS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu)}"
target_root="${CARGO_TARGET_DIR:-$PWD/target}"

phase_begin provision
if command -v just >/dev/null 2>&1; then
  v="$(just max-version)"
  just kotlinc "$v" >/dev/null
  just box-corpus "$v" >/dev/null
fi
phase_end provision

# The own-suite packages in one Cargo invocation, so every crate, krusty's library among them, is
# compiled once with one feature set. The root package's two integration targets are not built
# here: e2e runs in its own job from build-tool-bins' binary, and conformance is not an own suite.
# Cargo has no way to leave a target out of `--tests`, so the integration targets of the other
# packages are named one by one, from the manifests. Rendered rustc diagnostics are only in Cargo's
# JSON stream, so a failed build replays them to stderr.
own_packages=(krusty krusty-jvm krusty-native krusty-wasm krusty-cli krusty-lsp krusty-toolchain krusty-download krusty-test-support)
integration_tests=()
while IFS= read -r name; do
  integration_tests+=(--test "$name")
done < <(cargo metadata --no-deps --format-version 1 | jq -r --args '
    .packages[] | select(.name != "krusty" and (.name | IN($ARGS.positional[])))
    | .targets[] | select(.kind == ["test"]) | .name' "${own_packages[@]}")
[ "${#integration_tests[@]}" -ne 0 ] || { echo "own-tests: no integration test targets found" >&2; exit 1; }
# The compiler is built unoptimized here. These suites spend about two minutes running it and most of
# this job compiling it, so `gate`'s opt-level 2 for `krusty`, which the box corpus and e2e need,
# costs more than it returns. Assertions and overflow checks stay as `gate` sets them. On a 4-core
# host the cold build and unit run took 1163 s at opt-level 1 and 658 s at opt-level 0, and the
# unit harness peaked at 12.1 and 10.7 GiB; at opt-level 2 it did not fit in 13.7 GiB.
own_profile=(--profile gate --config 'profile.gate.package.krusty.opt-level=0')
phase_begin build
stream="$(mktemp)"
if ! cargo test --no-run "${own_profile[@]}" --message-format=json \
    "${own_packages[@]/#/--package=}" \
    --lib --bins "${integration_tests[@]}" >"$stream"; then
  jq -r 'select(.reason == "compiler-message") | .message.rendered // empty' "$stream" >&2 || true
  scripts/sarif-report.sh build-own-tests "$stream"
  exit 1
fi
# The product binaries the suites launch, from the same selection: in test mode `--bins` builds the
# binaries' unit harnesses, and only a package with an integration target gets its binaries built,
# which leaves out the CLI. The same packages and test targets again keep the dev-dependencies'
# features on, so every unit is already fresh and only the binaries link; a lone
# `cargo build -p krusty-cli` resolves another feature set and compiles krusty a second time.
cargo build "${own_profile[@]}" "${own_packages[@]/#/--package=}" \
  --lib "${integration_tests[@]}" --bin krusty --bin krusty-lsp
phase_end build
own_bins="$(jq -r -f scripts/own-test-binaries.jq "$stream")"
# The cfg(test) harness of krusty's library: the only lib target named `krusty`.
compiler_unit_tests="$(jq -r 'select(.reason == "compiler-artifact" and .profile.test == true
    and .target.name == "krusty" and .target.kind == ["lib"]) | .executable' "$stream")"
mapfile -t bins <<<"$own_bins"
rm -f "$stream"
[ -n "$compiler_unit_tests" ] || { echo "own-tests: compiler unit binary missing" >&2; exit 1; }

export KRUSTY_BIN="$target_root/gate/krusty"
export KRUSTY_LSP_BIN="$target_root/gate/krusty-lsp"
for binary in "$KRUSTY_BIN" "$KRUSTY_LSP_BIN"; do
  [ -x "$binary" ] || { echo "own-tests: binary missing after the build: $binary" >&2; exit 1; }
done

failed=()
for binary in "${bins[@]}"; do
  name="$(basename "$binary" | sed 's/-[0-9a-f]*$//')"
  run_test_binary "test-$name" "$KRUSTY_TEST_TIMEOUT_SECONDS" "$binary" --test-threads="$test_threads" \
    || failed+=("$name")
done
if [ "${#failed[@]}" -ne 0 ]; then
  echo "own-tests: FAIL — ${failed[*]}" >&2
  exit 1
fi

if [ -n "$own_tests_github_output" ]; then
  printf 'compiler_unit_tests=%s\n' "$compiler_unit_tests" >>"$own_tests_github_output"
fi
