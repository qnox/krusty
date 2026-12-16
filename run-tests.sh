#!/usr/bin/env bash
# Canonical test runner for krusty. Use only this script to run the suite.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

# The `gate` profile is unoptimized, so a test thread's default (~2 MiB) stack can overflow
# NON-DETERMINISTICALLY on legitimate deep recursion (e.g. multi-level inline splicing) — a frame-layout
# shift is enough to tip a passing run into `stack overflow, aborting`, which fails the whole binary (and
# the pre-push gate). Give the test threads a generous stack, matching `scripts/coverage.sh`.
export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}" # 128 MiB

# Bound every test-binary process, not just the corpus pass. A resolver/checker loop must terminate
# with the binary name, exact filter, and captured diagnostics instead of wedging the gate.
source "$(dirname "$0")/scripts/test-gate-defaults.sh"

cd "$(dirname "$0")"

# Shared with instrumented coverage, which executes the already-built test binaries directly.
source "$(dirname "$0")/scripts/test-deadline.sh"
source "$(dirname "$0")/scripts/libtest-shards.sh"
source "$(dirname "$0")/scripts/target-hygiene.sh"

# `gate` is a Cargo profile, not a target dir; and cargo never prunes `target/` itself. Refuse the
# `--target-dir target/gate` mistake and drop orphan codegen objects before the first build.
target_root="${CARGO_TARGET_DIR:-$PWD/target}"
[[ "$target_root" = /* ]] || target_root="$PWD/$target_root"
target_hygiene_reject_profile_dir "$target_root"
target_hygiene_prune "$target_root"

# Frontend/corpus diagnosis is part of the test workflow, not a separate release-build path. Keep it
# behind this harness so it receives the same provisioned Kotlin version and global deadline as the
# conformance gate. Extra arguments are passed directly to `survey` (`--parse-only`,
# `--frontend-only`, `--file`, `--samples`, `--report`).
if [ "${1:-}" = "--survey" ]; then
  shift
  command -v just >/dev/null 2>&1 || {
    echo "run-tests.sh --survey: just is required to provision the pinned Kotlin corpus" >&2
    exit 2
  }
  survey_version="$(just max-version)"
  export KRUSTY_KOTLINC="${KRUSTY_KOTLINC:-$(just kotlinc "$survey_version")}"
  survey_box="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$survey_version")}"
  if [ "${KRUSTY_SURVEY_TRACE:-0}" = "1" ]; then
    cargo build --profile gate -p krusty-jvm --bin survey --features trace
  else
    cargo build --profile gate -p krusty-jvm --bin survey
  fi
  survey_bin="$target_root/gate/survey"
  [[ -x "$survey_bin" ]] || {
    echo "run-tests.sh --survey: survey binary missing: $survey_bin" >&2
    exit 1
  }
  run_with_deadline "$KRUSTY_TEST_TIMEOUT_SECONDS" "$survey_bin" "$survey_box" "$@"
  exit $?
fi

# A focused run whose tests read no box or CLI corpus (the KLIB semantics lane) sets
# KRUSTY_PROVISION_BOX_CORPUS=0 so it does not fetch or cache inputs it never consumes.
if command -v just >/dev/null 2>&1; then
  v="$(just max-version)"
  just kotlinc "$v" >/dev/null
  if [ "${KRUSTY_PROVISION_BOX_CORPUS:-1}" != 0 ]; then
    just box-corpus "$v" >/dev/null
    # Every compiler plugin that keeps its own box corpus beside its code (`just plugin-corpora`).
    while read -r plugin; do
      just plugin-corpus "$plugin" "$v" >/dev/null
    done < <(just plugin-corpora)
  fi
else
  # Without `just` the reference compiler and the Kotlin/Native distribution are still provisioned
  # (by the same scripts the recipes call), so tests that need either never see them missing.
  # The box corpus and plugin corpora need `just`; a run that reads them requires it.
  v="${KRUSTY_LANGUAGE_VERSION:-$(grep -vE '^\s*(#|$)' kotlin-versions | awk '{print $1}' | bash scripts/sort-kotlin-versions.sh | awk '!/-/ { stable = $0 } END { print stable }')}"
  if [ -z "${KRUSTY_KOTLINC:-}" ]; then
    kotlinc_launcher="$(scripts/provision-kotlinc.sh "$v" "$PWD/target/cache/kotlinc/$v")"
    export KRUSTY_KOTLINC="$kotlinc_launcher"
  fi
  if [ -z "${KRUSTY_KOTLIN_NATIVE:-}" ]; then
    kotlin_native_root="$(scripts/kotlin-native.sh "$v" "$PWD/target/cache/kotlin-native")"
    export KRUSTY_KOTLIN_NATIVE="$kotlin_native_root"
  fi
fi

# Default to the fast-iteration `gate` profile (unoptimized → seconds-long rebuilds, but with
# overflow-checks/assertions off so krusty's wrapping arithmetic doesn't abort). The in-loop tests don't
# need optimization; release builds make the edit/build/test cycle slower overall.
profile_arg="--profile gate"
profile_overridden=0
for a in "$@"; do
  case "$a" in
    --release)
      echo "run-tests.sh uses the gate profile; --release slows the build/test cycle overall." >&2
      exit 2
      ;;
    --profile|--profile=*) profile_arg=""; profile_overridden=1 ;;
  esac
done

# Nightly libtest can print each test's duration. Stable libtest rejects the flag, so a stable run
# keeps the binary timing table and does not invent per-test numbers.
KRUSTY_LIBTEST_TIME_ARGS=""
rustc_release="$(rustc -vV 2>/dev/null | awk -F': ' '/^release:/ { print $2; exit }' || true)"
case "$rustc_release" in
  *nightly*) KRUSTY_LIBTEST_TIME_ARGS="-Z unstable-options --report-time --color never" ;;
esac
export KRUSTY_LIBTEST_TIME_ARGS

# Filtered/profile-specific runs are single-purpose. They still receive the global deadline: these are
# exactly the runs used while diagnosing a resolver loop, so letting the focused path hang would make
# the guard least effective where it matters most. Print the full cargo selection before `exec`; if the
# alarm fires, the last line identifies the active test/filter without relying on buffered test output.
if [ "$#" -ne 0 ] || [ "$profile_overridden" -ne 0 ]; then
  focused_timeout="$KRUSTY_TEST_TIMEOUT_SECONDS"
  test_target=""
  read_test_target=0
  for a in "$@"; do
    if [ "$read_test_target" -eq 1 ]; then
      test_target="$a"
      read_test_target=0
      continue
    fi
    case "$a" in
      --test) read_test_target=1 ;;
      --test=*) test_target="${a#--test=}" ;;
    esac
  done
  if [ "$test_target" = "e2e" ]; then
    focused_timeout="$KRUSTY_E2E_TIMEOUT_SECONDS"
  elif [ "$test_target" = "conformance" ]; then
    focused_timeout="$KRUSTY_CONFORMANCE_TIMEOUT_SECONDS"
  fi
  # Compile before starting the process deadline. A cold CI worker can spend close to a minute
  # building this profile; charging that time to the test process made a healthy conformance run
  # time out while the same already-built binary passed. The second Cargo invocation is a cached
  # executable lookup, so the deadline now measures the behavior it is intended to bound.
  echo "run-tests.sh: building focused test: cargo test $profile_arg --no-run $*" >&2
  cargo test $profile_arg --no-run "$@"
  focused_run_args=("$@")
  if [ -n "$KRUSTY_LIBTEST_TIME_ARGS" ]; then
    case " ${focused_run_args[*]} " in
      *" --report-time "*) ;;
      *)
        focused_rebuilt=()
        focused_has_dd=0
        for focused_arg in "${focused_run_args[@]}"; do
          focused_rebuilt+=("$focused_arg")
          if [ "$focused_arg" = "--" ]; then
            focused_has_dd=1
            # shellcheck disable=SC2206
            focused_rebuilt+=($KRUSTY_LIBTEST_TIME_ARGS)
          fi
        done
        if [ "$focused_has_dd" -eq 0 ]; then
          # shellcheck disable=SC2206
          focused_rebuilt+=(-- $KRUSTY_LIBTEST_TIME_ARGS)
        fi
        focused_run_args=("${focused_rebuilt[@]}")
        ;;
    esac
  fi
  echo "run-tests.sh: focused test execution timeout=${focused_timeout}s: cargo test $profile_arg ${focused_run_args[*]}" >&2
  focused_dir="$(mktemp -d)"
  focused_log="$focused_dir/focused.log"
  trap 'rm -rf "$focused_dir"' EXIT
  set +e
  run_with_deadline "$focused_timeout" cargo test $profile_arg "${focused_run_args[@]}" 2>&1 | tee "$focused_log"
  focused_status="${PIPESTATUS[0]}"
  set -e
  if [ -n "$KRUSTY_LIBTEST_TIME_ARGS" ]; then
    libtest_print_slow_tests "$focused_log"
  fi
  if [ "$focused_status" -ne 0 ]; then
    exit "$focused_status"
  fi

  # libtest treats a filter matching zero tests as success. For a focused run that is always a broken
  # filter, not a successful verification. Sum every test-binary summary because `cargo test FILTER`
  # can execute several binaries, most of which legitimately select zero tests.
  selected_tests="$(awk '
    /^test result: / {
      for (i = 1; i <= NF; i++) {
        if ($i == "passed;" || $i == "failed;" || $i == "measured;") {
          selected += $(i - 1)
        }
      }
      summaries++
    }
    END {
      if (summaries == 0) exit 2
      print selected + 0
    }
  ' "$focused_log")" || {
    echo "run-tests.sh: focused cargo run produced no test summary" >&2
    exit 1
  }
  if [ "$selected_tests" -eq 0 ]; then
    echo "run-tests.sh: test filter matched zero tests: $*" >&2
    exit 1
  fi
  exit 0
fi

# Hundreds of e2e tests resolve `java.*` against the JDK's `lib/modules` jimage. Without it they all
# fail identically, minutes into the run, with a bare `.expect` panic and no hint of the cause — which
# reads exactly like a mass regression. Stop before building instead. `just test` and the lefthook
# pre-push gate both land here, so a shell without JAVA_HOME is caught before it can waste a full run.
if [ -n "${KRUSTY_SURVEY_JDK_MODULES:-}" ]; then
  if [ ! -f "${KRUSTY_SURVEY_JDK_MODULES}" ]; then
    echo "run-tests.sh: KRUSTY_SURVEY_JDK_MODULES is set but is not a file:" >&2
    echo "  ${KRUSTY_SURVEY_JDK_MODULES}" >&2
    echo "It must point at a JDK's lib/modules jimage. Unset it to fall back to JAVA_HOME." >&2
    exit 2
  fi
else
  # Matches the precedence in `krusty::toolchain::jdk_modules`.
  jdk_home="${JAVA_HOME:-${KRUSTY_REF_JAVA_HOME:-}}"
  if [ -z "${jdk_home}" ]; then
    echo "run-tests.sh: JAVA_HOME is not set, so the JVM-backed tests cannot run." >&2
    echo "There is no fallback to /usr/libexec/java_home — the variable must be set explicitly." >&2
    if [ "$(uname -s)" = "Darwin" ] && [ -x /usr/libexec/java_home ]; then
      echo "Try: JAVA_HOME=\"\$(/usr/libexec/java_home -v 21)\" $0" >&2
    else
      echo "Set it to a JDK 21+ home and re-run." >&2
    fi
    exit 2
  fi
  if [ ! -f "${jdk_home}/lib/modules" ]; then
    echo "run-tests.sh: no lib/modules jimage under JAVA_HOME:" >&2
    echo "  ${jdk_home}" >&2
    echo "That path is not a JDK home. A package-manager prefix is the usual mistake — the real home" >&2
    echo "is often a subdirectory (e.g. .../openjdk@21/libexec/openjdk.jdk/Contents/Home)." >&2
    exit 2
  fi
fi

logdir="$(mktemp -d)"
cleanup() { rm -rf "$logdir"; }
trap cleanup EXIT

# Full-suite harness: build once, then run test binaries in parallel. Plain `cargo test` runs each
# integration-test binary sequentially, which is slow for this repo because many binaries pay JVM
# startup/warmup costs. Running binaries concurrently keeps each binary's in-process shared JVM runner
# while avoiding the sequential binary bottleneck.
build_log="$logdir/build.log"
cargo build --color never --profile gate -p krusty-cli
failure_manifest="${KRUSTY_FAILURE_MANIFEST:-$target_root/gate/failed-tests.txt}"
cli_name="krusty"
[[ "${OS:-}" = "Windows_NT" ]] && cli_name="krusty.exe"
export KRUSTY_BIN="$target_root/gate/$cli_name"
[[ -x "$KRUSTY_BIN" ]] || { echo "run-tests.sh: compiler binary missing: $KRUSTY_BIN" >&2; exit 1; }
cargo test --workspace --color never --profile gate --no-run 2>&1 | tee "$build_log"

bins=()
while IFS=$'\t' read -r target path; do
  case "$target" in
    *"src/main.rs"|"unittests src/bin/"*) continue ;;
  esac
  bins+=("$path")
done < <(sed -nE 's/.*[Ee]xecutable ([^(]+) \(([^)]+)\)/\1\t\2/p' "$build_log" | sort -u)

# KRUSTY_TEST_EXCLUDE: comma-separated test-binary base names to skip (e.g. the slow external-corpus
# suites for the fast pre-push run). Matched against each binary's name with the cargo hash stripped.
# Used by `just test-fast`; empty by default so the normal gate runs everything.
if [ -n "${KRUSTY_TEST_EXCLUDE:-}" ]; then
  IFS=',' read -r -a _excl <<<"$KRUSTY_TEST_EXCLUDE"
  kept=()
  for b in "${bins[@]}"; do
    stem="$(basename "$b" | sed -E 's/-[0-9a-f]+$//')"
    skip=0
    for e in "${_excl[@]}"; do [ "$stem" = "$e" ] && skip=1 && break; done
    [ "$skip" -eq 0 ] && kept+=("$b")
  done
  bins=("${kept[@]}")
fi

if [ "${#bins[@]}" -eq 0 ]; then
  echo "run-tests.sh: no test binaries scheduled after build/filter" >&2
  exit 1
fi

# Portable epoch milliseconds. GNU `date +%s%3N` yields millis, but BSD/macOS `date` has no `%N` and
# emits a literal `N` (`1700000000N`), which would poison the `$((end - start))` arithmetic below and
# abort the whole run under `set -e`. Detect a non-numeric result and fall back to python3 (true millis)
# or whole-second precision — the value only feeds the cosmetic TIMINGS report, so coarser is fine.
epoch_ms() {
  local t
  t="$(date +%s%3N 2>/dev/null)"
  case "$t" in
    '' | *[!0-9]*)
      if command -v python3 >/dev/null 2>&1; then
        python3 -c 'import time; print(int(time.time()*1000))'
      else
        echo $(($(date +%s) * 1000))
      fi
      ;;
    *) printf '%s\n' "$t" ;;
  esac
}
export -f epoch_ms

# A run's identity must include its filter, not just the binary. The conformance split below runs the
# SAME binary multiple times with different filters; keying the log on `basename` alone once let a
# later passing run overwrite an earlier failure and made the real output invisible. Slugify the
# filter args — dropping `--test-threads=N`, which is scheduling noise, not identity — so each pass
# owns a distinct log and TIMINGS row.
run_label() {
  printf '%s' "$1" \
    | sed -E 's/--test-threads=[0-9]+//g' \
    | tr -cs 'A-Za-z0-9_' '-' \
    | sed -e 's/^-*//' -e 's/-*$//'
}
export -f run_label

run_one() {
  local b="${2%%::*}" extra="" name slug status=0
  local explicit_label="${3:-}" description
  if [ "$2" != "$b" ]; then extra="${2#*::}"; fi
  name="$(basename "$b")"
  if [ -n "$explicit_label" ]; then
    slug="$explicit_label"
  else
    slug="$(run_label "$extra")"
  fi
  if [ -n "$slug" ]; then name="$name@$slug"; fi
  # The slug is lossy (`--test-threads=N` stripped, punctuation folded), so a future split whose
  # passes differ only along a dropped axis would collide and silently resurrect the overwrite bug
  # this naming exists to prevent. Disambiguate instead. Only same-binary splits can collide, and
  # those are scheduled sequentially from the main shell, so no locking is needed: every run in the
  # concurrent xargs pool has a distinct binary basename and an empty slug.
  local uniq="$name" n=1
  while [ -e "$1/$uniq.log" ]; do
    n=$((n + 1))
    uniq="$name#$n"
  done
  name="$uniq"
  local start end ms
  start="$(epoch_ms)"
  if run_with_deadline "$KRUSTY_TEST_TIMEOUT_SECONDS" "$b" $extra $KRUSTY_LIBTEST_TIME_ARGS >"$1/$name.log" 2>&1; then
    :
  else
    status=$?
  fi
  if [ "$status" -ne 0 ]; then
    # Log name first so the report reads the failing pass's own output; the description carries the
    # filter so two passes of one binary are told apart on sight.
    description="$b"
    if [ -n "$explicit_label" ]; then
      description="$description [$explicit_label]"
    elif [ -n "$extra" ]; then
      description="$description [$extra]"
    fi
    printf '%s\t%s\n' "$name" "$description" >>"$1/FAILED"
    if [ "$status" -eq 124 ]; then
      printf '%s\t%s\n' "$name" "$description" >>"$1/TIMED_OUT"
    fi
  fi
  end="$(epoch_ms)"
  ms=$((end - start))
  printf '%08d %s\n' "$ms" "$name" >>"$1/TIMINGS"
}
export -f run_one

ncpu="$(nproc 2>/dev/null || sysctl -n hw.ncpu)"

# The conformance binary contains external corpus/reference-toolchain suites. Run it alone before
# the product test binary to avoid core contention and to keep fast/coverage exclusion binary-scoped.
# The target codegen corpus tests are memory-heavy, so run each in its own process. Focused Native
# and Wasm tests then run in explicit target-owned processes with required setup; the final generic
# pass excludes both complete target modules. This still executes the full conformance binary's test
# set without silently running target tests under JVM setup. The remaining independent JVM-backed
# tests get real threads (bounded: each can hold a compiler-server/runner JVM, so `ncpu` capped at 4
# keeps the JVM count sane on big hosts).
conf_threads="$ncpu"; [ "$conf_threads" -gt 4 ] && conf_threads=4
gate="$(printf '%s\n' "${bins[@]}" | grep '/conformance-' || true)"
if [ -n "$gate" ]; then
  echo "run-tests.sh: conformance jvm-box" >&2
  KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_CONFORMANCE_TIMEOUT_SECONDS" \
    run_one \
      "$logdir" "$gate::--exact kotlin_box_ir_jvm_conformance::kotlin_codegen_box_conformance --test-threads=1" \
      "jvm-box"
  # The native box lane compiles, links and runs every accepted case in one process under its own
  # suite-wide deadline. It reads the same committed platform/version expectations locally and in
  # CI; KRUSTY_BLESS_BOX_EXPECTATIONS=1 is the explicit local update path.
  echo "run-tests.sh: conformance native-box" >&2
  KRUSTY_REQUIRE_NATIVE_CONFORMANCE=1 \
    KRUSTY_TEST_THREADS="$conf_threads" \
    KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS" \
    run_one \
      "$logdir" \
      "$gate::--exact kotlin_box_native_conformance::kotlin_codegen_box_native_conformance --test-threads=1" \
      "native-box"
  echo "run-tests.sh: conformance native-focused" >&2
  KRUSTY_REQUIRE_NATIVE_CONFORMANCE=1 \
    KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS" \
    run_one \
      "$logdir" \
      "$gate::kotlin_box_native_conformance:: --skip kotlin_box_native_conformance::kotlin_codegen_box_native_conformance --test-threads=1" \
      "native-focused"
  # The two Wasm corpus lanes run every accepted case under Node.js. Their focused companion pass
  # below requires both target setups, matching the Wasm CI row.
  for lane in wasm_js wasm_wasi; do
    echo "run-tests.sh: conformance ${lane//_/-}-box" >&2
    KRUSTY_TEST_THREADS="$conf_threads" \
      KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS" \
      run_one \
        "$logdir" \
        "$gate::--exact kotlin_box_wasm_conformance::kotlin_codegen_box_${lane}_conformance --test-threads=1" \
        "${lane//_/-}-box"
  done
  echo "run-tests.sh: conformance wasm-focused" >&2
  KRUSTY_REQUIRE_WASM_JS_CONFORMANCE=1 \
    KRUSTY_REQUIRE_WASM_WASI_CONFORMANCE=1 \
    KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS" \
    run_one \
      "$logdir" \
      "$gate::kotlin_box_wasm_conformance:: --skip kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_js_conformance --skip kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_wasi_conformance --test-threads=1" \
      "wasm-focused"
  KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_CONFORMANCE_TIMEOUT_SECONDS" \
    run_one "$logdir" "$gate::--skip kotlin_codegen_box_conformance --skip kotlin_box_native_conformance:: --skip kotlin_box_wasm_conformance:: --test-threads=$conf_threads"
fi
jobs="${KRUSTY_TEST_JOBS:-$ncpu}"
# Per-binary test threads for the SMALL binaries run in the cross-binary xargs pool: keep 1 so `-P jobs`
# parallelizes ACROSS those fast unit-style suites without each ALSO spawning `ncpu` threads and
# over-subscribing the cores.
threads="${KRUSTY_TEST_THREADS:-1}"

rest=()
while IFS= read -r b; do
  rest+=("$b")
done < <(printf '%s\n' "${bins[@]}" | grep -v '/conformance-')

# The e2e binary joins the product e2e tests, many of which drive the real kotlinc plus a persistent
# JVM box runner. Run it once — after conformance, before the small-binary pool — with
# `--test-threads=$ncpu` so its tests parallelize internally, and size the per-process box-runner pool
# to match so in-flight `box()` calls do not queue on too few runners. The suite is one process under
# KRUSTY_E2E_TIMEOUT_SECONDS. Do not split it to stay under the ordinary two-minute ceiling.
e2e_bin="$(printf '%s\n' "${rest[@]}" | grep '/e2e-' | head -1 || true)"
pool="${KRUSTY_BOX_RUNNER_POOL:-$ncpu}"
if [ -n "$e2e_bin" ]; then
  echo "run-tests.sh: e2e (timeout=${KRUSTY_E2E_TIMEOUT_SECONDS}s)" >&2
  KRUSTY_TEST_TIMEOUT_SECONDS="$KRUSTY_E2E_TIMEOUT_SECONDS" \
    KRUSTY_BOX_RUNNER_POOL="$pool" \
    run_one "$logdir" "$e2e_bin::--test-threads=$ncpu"
fi

# Everything except conformance and e2e — small suites parallelized across binaries.
pool_bins=()
while IFS= read -r b; do
  pool_bins+=("$b")
done < <(printf '%s\n' "${rest[@]}" | grep -v '/e2e-')

if [ "${#pool_bins[@]}" -gt 0 ]; then
  printf '%s\n' "${pool_bins[@]}" \
    | xargs -P "$jobs" -I{} bash -c 'run_one "$0" "$1::--test-threads='"$threads"'"' "$logdir" {}
fi

if [ -n "$KRUSTY_LIBTEST_TIME_ARGS" ]; then
  slow_logs=()
  while IFS= read -r slow_log; do
    slow_logs+=("$slow_log")
  done < <(find "$logdir" -name '*.log' -type f | LC_ALL=C sort)
  libtest_print_slow_tests "${slow_logs[@]}"
fi

if [ -f "$logdir/FAILED" ]; then
  manifest_tmp="$logdir/failed-tests.txt"
  : >"$manifest_tmp"
  echo "=== FAILED TEST MANIFEST ==="
  while IFS=$'\t' read -r name _; do
    log="$logdir/$name.log"
    [ -f "$log" ] || continue
    # Libtest writes two `failures:` sections: captured panic output first, then the final list.
    # Reset at every marker and print only the names accumulated immediately before `test result:`;
    # otherwise indented javap headings such as `Code:` are mistaken for test identities.
    awk '
      /^failures:$/ { delete failed; count = 0; collecting = 1; next }
      /^test result:/ {
        if (collecting) for (i = 1; i <= count; i++) print failed[i]
        collecting = 0
        next
      }
      collecting && /^    [[:alnum:]_][[:alnum:]_:]*$/ {
        sub(/^    /, "")
        failed[++count] = $0
      }
    ' "$log" >>"$manifest_tmp"
  done <"$logdir/FAILED"
  # Preserve first-seen suite order while removing duplicate identities emitted by an abnormal
  # binary. This file survives the temporary per-run logs and is the bounded repair set for the
  # next iteration; a later authoritative full run replaces it atomically.
  awk '!seen[$0]++' "$manifest_tmp" >"$manifest_tmp.unique"
  mkdir -p "$(dirname "$failure_manifest")"
  cp "$manifest_tmp.unique" "$failure_manifest.tmp"
  mv "$failure_manifest.tmp" "$failure_manifest"
  sed -n '1,$p' "$failure_manifest"
  echo "run-tests.sh: persisted failed test IDs to $failure_manifest" >&2
  echo "=== FAILED TEST BINARIES ==="
  while IFS=$'\t' read -r name desc; do
    echo "----- $desc -----"
    log="$logdir/$name.log"
    if [ ! -f "$log" ]; then
      echo "(log missing: $name)"
      continue
    fi
    # Libtest repeats captured panics and the complete failed-test list after its `failures:` marker.
    # Printing that suffix preserves actionable diagnostics without replaying thousands of passing
    # test lines and truncating the actual summary out of CI logs.
    if grep -q '^failures:' "$log"; then
      sed -n '/^failures:/,$p' "$log"
    else
      tail -200 "$log"
    fi
  done <"$logdir/FAILED"
  echo "=== SLOWEST TEST BINARIES ==="
  sort -rn "$logdir/TIMINGS" | awk 'NR <= 20 {printf "%7.2fs  %s\n", $1 / 1000, $2}'
  exit 1
fi

echo "=== SLOWEST TEST BINARIES ==="
if [ ! -f "$logdir/TIMINGS" ]; then
  echo "run-tests.sh: no test binaries ran; scheduled ${#bins[@]} binaries" >&2
  exit 1
fi
# awk limits to 20 rows (rather than `| head -20`): head closing the pipe early makes `sort` take
# SIGPIPE, which under `set -o pipefail` fails this cosmetic diagnostic — and thus the whole (green)
# run — with 141. Letting awk consume all of sort's output keeps the pipeline exit status 0.
sort -rn "$logdir/TIMINGS" | awk 'NR <= 20 {printf "%7.2fs  %s\n", $1 / 1000, $2}'
mkdir -p "$(dirname "$failure_manifest")"
: >"$failure_manifest.tmp"
mv "$failure_manifest.tmp" "$failure_manifest"
echo "all test binaries passed"
