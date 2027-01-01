#!/usr/bin/env bash
# Pre-push smoke check: the failures most red tries are made of, in minutes instead of a full CI run.
# It is not the gate (`./run-tests.sh` and CI are); it is what to run before every push.
#
#   scripts/smoke.sh [base-rev]        base defaults to origin/master; use the parent PR's branch
#                                      (`origin/<parent-branch>`) for a stacked PR, or the
#                                      branch's own remote head to check only unpushed commits
#
# The branch's own change is what its first-parent, non-merge commits in base..HEAD touch. Merges of
# master or of a parent pull request bring code their own runs already checked, so they select
# nothing here.
#
# What would fail a run late is checked first (scripts/smoke-preflight.sh): a shallow clone is
# completed, and a missing tool or JDK stops the run before any build. The reference toolchain and
# the JDKs the tests use are provisioned before the build, and a failed download stops the run.
#
# In order, stopping at the first failure:
#   1. attribution and outcome lists of the commits in base..HEAD;
#   2. every check of CI's lint job, run on this branch merged into origin/master (what the merge
#      queue builds), as parallel jobs beside the build of step 3, listed by that merged tree's
#      scripts/smoke-lint-checks.sh: rustfmt (`just fmt-check`, which
#      also covers `tests/*_e2e.rs`), the legacy baseline, the workflow pins, the Gradle wrappers,
#      the pinned IntelliJ patch, the site's build and tests, and, when the change
#      touches scripts, the justfile or workflows, the script self-tests (`just lint-tests`). Each
#      reports as soon as it ends; a failed one's log follows the build, which stops the run there;
#   3. ONE cargo build of every test binary the later steps run, so the compiler is built once;
#      then the clippy baseline, which waits for the build instead of running beside it (two rustc
#      processes over the whole workspace exhaust a 16 GB machine). Inside a cargo run, a compile
#      starts only when its measured peak fits beside the ones running, within the memory the
#      machine had free when that run started (scripts/rustc-memory-admission.sh), so a sandbox
#      whose memory several builds share is not OOM-killed. Each of these cargo runs (the test
#      binaries, the CLI, clippy) also holds a
#      machine-wide advisory lock (scripts/build-lock.sh, `flock` on ${XDG_RUNTIME_DIR:-/tmp}/
#      krusty-build.lock, dropped by the kernel when its holder dies), so the builds of concurrent smoke
#      runs take turns and print `smoke: waiting for another build ...` instead of being OOM-killed
#      together. The lock is held around a build only, never across a run, so conformance lanes are not
#      queued behind another run's build; a warm build waits as long as the build in front of it
#      (minutes, if that one is cold), and KRUSTY_SMOKE_NO_BUILD_LOCK=1 skips the wait;
#   4. the downloads the lib tests need and do not provision themselves (scripts/smoke-provision.sh:
#      the plugin corpus jars and KLIB runtimes, the coroutines runtime, the target stdlib KLIBs;
#      cached ones are skipped), then the lib tests of krusty and of the backend crates. A failed
#      download is reported as `smoke: environment: could not download <artifact> (<reason>)` and
#      does not stop the run: the lib tests that do not need it still run, a test that does fails
#      with its own message, and the run ends with a line saying the failure followed an
#      environment problem;
#   5. the e2e modules (`tests/*_e2e.rs`) this change touches, and those that name a plugin whose
#      source (`src/plugins/<name>/`) it touches, then the build-tools packaging
#      (`scripts/package-build-tools.sh`: compile, test, jar twice) for every supported Kotlin
#      release when it touches `tools/krusty-build-tools` or that script;
#   6. the conformance entries CI runs for the lanes this change can affect (see select_lanes), in
#      parallel jobs, on the newest Kotlin version, and on the others too if it fails: per lane
#      (JVM, Native, wasm-js, wasm-wasi) an even sample of the box corpus and the owned regressions
#      (`tests/box_regressions/`), the non-box conformance (CLI and bytecode corpora), the focused
#      Native and Wasm tests, and the diagnostics lane when this change can move what krusty
#      reports (see select_diagnostics).
#      On the newest version the JVM lane runs the whole box corpus instead of a sample, so the
#      byte-identity ratchet (`tests/box_byte_non_identical/`) is judged in both directions: a case
#      that newly diverges from kotlinc and a listed case that is identical now both fail here,
#      before the merge queue finds them. The reference compiler's class dumps are cached under
#      target/cache/class-dumps, so only the first run pays for compiling them.
#
# Every test process runs under the harness's configurable deadlines (scripts/test-gate-defaults.sh).
#
# Knobs: KRUSTY_SMOKE_BOX_LIMIT (corpus cases sampled per lane, default 150; 0 runs the owned
# regressions only), KRUSTY_SMOKE_LANES (overrides the selected lanes, e.g. "jvm native wasm-js
# wasm-wasi"; empty runs no box lane), KRUSTY_SMOKE_VERSIONS (default: newest, then the rest on failure;
# "all" runs every version, or list versions), KRUSTY_SMOKE_JOBS (parallel jobs, default half the CPUs, fewer on a host with less memory),
# KRUSTY_SMOKE_REGRESSIONS_TIMEOUT_SECONDS (deadline of the owned-regression run per lane, default
# 7200), KRUSTY_SMOKE_DIAGNOSTICS=1 (always run the diagnostics lane),
# KRUSTY_SMOKE_BYTE_IDENTITY=0 (sample the newest version's JVM lane too, skipping the whole-corpus
# byte-identity run; its deadline is KRUSTY_SMOKE_BYTE_IDENTITY_TIMEOUT_SECONDS, default 3600),
# KRUSTY_SMOKE_PROVISION=0 (skip the download step), KRUSTY_SMOKE_PROVISION_TIMEOUT_SECONDS (deadline of
# each of its two sources, default 3600),
# KRUSTY_SMOKE_NO_BUILD_LOCK=1 (skip the machine-wide build lock, below),
# KRUSTY_JDK_CACHE (where missing JDK 8, 11, 17, 21 and 25 are downloaded),
# CARGO_INCREMENTAL (default 0: the builds keep no incremental state; 1 keeps it, at about 20 GB).
# KRUSTY_HARNESS_OPT_LEVEL (default 0, the krusty unit-test harness alone; empty keeps the gate
# profile's level), KRUSTY_SMOKE_LIB_TEST_TIMEOUT_SECONDS (its deadline, default 600),
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/.." && pwd)"
cd "$repo_root"
source scripts/test-gate-defaults.sh
source scripts/test-deadline.sh
source scripts/smoke-preflight.sh
source scripts/build-lock.sh
source scripts/smoke-lint.sh
source scripts/rustc-memory-budget.sh

# A run builds each checkout once, so it keeps no incremental state: that state took over 20 GB of a
# sandbox's disk, more than the rest of the build together, and filled it.
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
# The setting alone, for the scenario test: no checks, no build.
if [ "${KRUSTY_SMOKE_PRINT_INCREMENTAL:-}" = 1 ]; then
  printf '%s\n' "$CARGO_INCREMENTAL"
  exit 0
fi

# A shallow clone fails history checks deep into a run, so it is completed before anything else.
require_full_history

base="${1:-origin/master}"
git rev-parse --verify --quiet "$base^{commit}" >/dev/null || {
  echo "smoke: unknown base revision: $base" >&2
  exit 2
}
fork="$(git merge-base "$base" HEAD)"
limit="${KRUSTY_SMOKE_BOX_LIMIT:-150}"
start=$SECONDS

step() { printf '\nsmoke: [%3ss] %s\n' "$((SECONDS - start))" "$*" >&2; }

# Every path the branch's own commits touch, including a deletion and both sides of a rename: what
# a change can affect, which selects the lanes and checks. A path that no longer exists still changed
# the effective inputs (a deleted expectation list), so it is not filtered out.
affected() {
  git log --first-parent --no-merges --no-renames --name-only --format= "$fork..HEAD" -- "$@" | sort -u
}

# The affected paths that still exist at HEAD: the executable inputs (E2E modules, owned regressions)
# a step can run.
changed() {
  affected "$@" | while IFS= read -r file; do [ -e "$file" ] && printf '%s\n' "$file"; done
}

# The box lanes a change can affect. A backend crate, or its expected-failure lists, selects its own
# lanes; the shared KLIB lowering selects the KLIB lanes; the class-file layer selects JVM. Any other
# compiler source, a shared regression, a conformance script, the harness, or the build selects
# every lane. This script, its test, the workflows and documentation select none.
select_lanes() {
  local file jvm=0 native=0 wasm=0
  while IFS= read -r file; do
    case "$file" in
      crates/krusty-jvm/* | src/jvm/* | tests/box_expected_failures/jvm*) jvm=1 ;;
      crates/krusty-native/* | tests/box_expected_failures/native* | tests/klib_uncovered_implementations/native/*) native=1 ;;
      crates/krusty-wasm/* | tests/box_expected_failures/wasm*) wasm=1 ;;
      src/klib_lowering/* | src/klib/*) native=1 wasm=1 ;;
      *.md | docs/* | scripts/smoke.sh | scripts/smoke-lint-checks.sh | scripts/check-quirk-table.sh | scripts/smoke-provision.sh | scripts/test-smoke-selection.sh | scripts/test-smoke-provision.sh | .github/*) ;;
      src/* | crates/* | tests/* | scripts/* | build.rs | Cargo.toml | Cargo.lock | .cargo/* | justfile)
        jvm=1 native=1 wasm=1 ;;
    esac
  done < <(affected)
  local selected=()
  [ "$jvm" = 0 ] || selected+=(jvm)
  [ "$native" = 0 ] || selected+=(native)
  [ "$wasm" = 0 ] || selected+=(wasm-js wasm-wasi)
  printf '%s\n' "${selected[*]}"
}
lanes="${KRUSTY_SMOKE_LANES-$(select_lanes)}"

# Whether to run the diagnostics lane, which scores what krusty reports on kotlinc's diagnostics test
# data. It compiles for the JVM, so any compiler source or build change can move its verdicts, except
# one confined to the Native or Wasm backend or the KLIB code; the merge queue runs it for every
# change. So do its expectations, its tests and its script.
select_diagnostics() {
  local file
  [ "${KRUSTY_SMOKE_DIAGNOSTICS:-}" != 1 ] || { echo 1; return; }
  while IFS= read -r file; do
    case "$file" in
      tests/diagnostics_false_accepts/* | tests/diagnostics_not_scored/* | tests/diagnostics_ledger_mismatches/* | \
        tests/kotlin_diagnostics_jvm_conformance.rs | tests/kotlin_diagnostics_ledger_jvm_conformance.rs | \
        tests/diagnostic_markers.rs | scripts/diagnostics-conformance.sh) echo 1; return ;;
      crates/krusty-native/* | crates/krusty-wasm/* | src/klib_lowering/* | src/klib/* | *.md) ;;
      src/* | crates/* | build.rs | Cargo.toml | Cargo.lock | .cargo/* | kotlin-versions) echo 1; return ;;
    esac
  done < <(affected)
  echo 0
}
diagnostics="$(select_diagnostics)"

# The conformance jobs of <version>, given the <newest> supported one.
version_jobs() { # <version> <newest>
  local lane
  for lane in $lanes; do echo "$lane"; done
  [ -z "$lanes" ] || echo nonbox
  case " $lanes " in *" native "*) echo native-focus ;; esac
  case " $lanes " in *" wasm-js "* | *" wasm-wasi "*) echo wasm-focus ;; esac
  if [ "$diagnostics" = 1 ] && [ "$1" = "$2" ]; then echo diagnostics; fi
}
# The jobs alone, for the scenario test: "<version> <newest>", no checks, no build.
if [ -n "${KRUSTY_SMOKE_PRINT_JOBS:-}" ]; then
  version_jobs $KRUSTY_SMOKE_PRINT_JOBS
  exit 0
fi
# Whether any job runs, so the conformance binary has to be built.
conformance=0
[ -z "$lanes" ] && [ "$diagnostics" != 1 ] || conformance=1

# The e2e modules a change can affect: the modules it changes, and the modules that name a plugin
# whose source it changes. A plugin is the directory (or file stem) directly under src/plugins/ that
# a changed path is in; a module covers it when its file, or any file of its directory, names the
# plugin as a word. A source file directly under src/plugins/ belongs to no plugin.
e2e_modules_for() {
  {
    changed 'tests/*_e2e.rs' 'tests/*_e2e/*.rs' | sed -E 's#^tests/([^/]+_e2e)(/.*)?\.rs$#\1#; s#^tests/([^/]+_e2e)/.*#\1#'
    affected 'src/plugins/*/*' | sed -E 's#^src/plugins/([^/]+)/.*#\1#' | sort -u | while IFS= read -r plugin; do
      grep -liw -- "$plugin" tests/*_e2e.rs || true
      for dir in tests/*_e2e/; do
        ! grep -rqiw -- "$plugin" "$dir" || printf '%s\n' "${dir%/}.rs"
      done
    done | sed -E 's#^tests/##; s#\.rs$##'
  } | sort -u | sed 's#$#::#'
}
e2e_modules=()
while IFS= read -r module; do
  e2e_modules+=("$module")
done < <(e2e_modules_for)
# The selection alone, for the scenario test: no checks, no build.
if [ "${KRUSTY_SMOKE_PRINT_E2E:-}" = 1 ]; then
  printf '%s\n' "${e2e_modules[@]}"
  exit 0
fi

# The selection alone, for the scenario test: no checks, no build.
if [ "${KRUSTY_SMOKE_PRINT_LANES:-}" = 1 ]; then
  printf '%s\n' "$lanes"
  exit 0
fi

if [ "${KRUSTY_SMOKE_PRINT_DIAGNOSTICS:-}" = 1 ]; then
  printf '%s\n' "$diagnostics"
  exit 0
fi

# How much of the box corpus the JVM lane of <version> runs, given the <newest> supported version:
# "full" judges the byte-identity ratchet both ways, "sampled" only catches a newly divergent case
# among the sample and the owned regressions.
jvm_scope() { # <version> <newest>
  if [ "$1" = "$2" ] && [ "${KRUSTY_SMOKE_BYTE_IDENTITY:-1}" != 0 ]; then
    echo full
  else
    echo sampled
  fi
}
# The scope alone, for the scenario test: "<version> <newest>", no checks, no build.
if [ -n "${KRUSTY_SMOKE_PRINT_JVM_SCOPE:-}" ]; then
  jvm_scope $KRUSTY_SMOKE_PRINT_JVM_SCOPE
  exit 0
fi

# The krusty unit-test harness is by far the heaviest compile. Unoptimized it peaks about 2.4 GiB
# lower and builds four times faster, so a sandbox has room to spare for it; it runs slower, so it
# gets a deadline of its own below, and is removed afterwards so no later cargo run takes it for the
# gate profile's.
export KRUSTY_HARNESS_OPT_LEVEL="${KRUSTY_HARNESS_OPT_LEVEL-0}"
# The setting alone, for the scenario test: no checks, no build.
if [ "${KRUSTY_SMOKE_PRINT_HARNESS_OPT_LEVEL:-}" = 1 ]; then
  printf '%s\n' "$KRUSTY_HARNESS_OPT_LEVEL"
  exit 0
fi

# The budget alone, for the scenario test: no checks, no build.
if [ "${KRUSTY_SMOKE_PRINT_RUSTC_MEMORY:-}" = 1 ]; then
  budget_rustc_memory
  printf '%s\n' "$KRUSTY_RUSTC_MEMORY_MIB"
  exit 0
fi

# What cleanup removes. Each stays empty until the step that creates it.
merge_dir=""
lint_logs=""
artifacts=""
logdir=""
cleanup() {
  [ "${#lint_pids[@]}" = 0 ] || kill "${lint_pids[@]}" 2>/dev/null || true
  [ -z "$merge_dir" ] || { git worktree remove --force "$merge_dir" >/dev/null 2>&1 || true; rm -rf "$merge_dir"; }
  [ -z "$lint_logs" ] || rm -rf "$lint_logs"
  [ -z "$logdir" ] || rm -rf "$logdir"
  [ -z "$artifacts" ] || { drop_overridden_harness "$artifacts"; rm -f "$artifacts"; }
}
trap cleanup EXIT

# Checks out what the merge queue builds, this branch merged into origin/master, into the throwaway
# worktree $merge_dir.
merge_with_master() {
  local merge_tree merge_commit
  step "fetching origin/master"
  git fetch --quiet origin master || echo "smoke: could not fetch origin/master; merging with the local copy" >&2
  step "merging with origin/master"
  merge_tree="$(git merge-tree --write-tree HEAD origin/master)" || {
    echo "smoke: this branch does not merge cleanly into origin/master; resolve the conflict first" >&2
    exit 1
  }
  merge_commit="$(git commit-tree "$merge_tree" -p HEAD -p origin/master -m 'smoke merge')"
  merge_dir="$(mktemp -d)"
  git worktree add --quiet --detach "$merge_dir" "$merge_commit"
}

# The lint list alone, for the scenario test: the checks' names, without running them.
if [ "${KRUSTY_SMOKE_PRINT_LINT:-}" = 1 ]; then
  merge_with_master
  lint_job() { printf '%s\n' "$1"; }
  source "$merge_dir/scripts/smoke-lint-checks.sh"
  exit 0
fi

require_smoke_tools "$lanes"

step "attribution and outcome lists ($fork..HEAD)"
bash scripts/check-attribution.sh "$fork..HEAD"
bash scripts/check-outcome-lists.sh "$fork" HEAD

# Every lint check CI's lint job runs, on what the merge queue builds: this branch merged into
# origin/master, in a throwaway worktree. A branch that is clean on its own base can still fail
# once the merges that landed since are combined with it (a legacy cap, a baseline row, a format
# drift in a neighbouring file), so none of them is judged on the branch alone. The checks are
# independent, so they run as parallel jobs while the test binaries build; their logs are printed
# only for a failure, and the step after the build waits for all of them.
merge_with_master
lint_logs="$(mktemp -d)"

step "lint checks on the merge with origin/master (parallel)"
# The list is read from the tree the checks run on, not from this branch: a branch behind master
# would otherwise name a script master has removed, or miss a check master has added.
source "$merge_dir/scripts/smoke-lint-checks.sh"

# Exported here as well as inside the locked builds below, which run in subshells: whatever builds
# later (an e2e test, the packaging script) then shares the same target and the same admission.
budget_rustc_memory
# The lanes and the target lib tests read the exact reference toolchain of the version under test.
v="${KRUSTY_LANGUAGE_VERSION:-$(just max-version)}"
export KRUSTY_LANGUAGE_VERSION="$v"
require_provisioned KRUSTY_KOTLINC just kotlinc "$v"
require_provisioned KRUSTY_KOTLIN_BOX_DIR just box-corpus "$v"
require_provisioned KRUSTY_KOTLIN_NATIVE just kotlin-native "$v"
provision_smoke_jdks
just platform-libraries "$v" >/dev/null
export KRUSTY_DEPS_CACHE="${KRUSTY_DEPS_CACHE:-$PWD/target/cache/krusty-deps}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"
# A local checkout has no published recorded-byte archive, so the reference compiler compiles a
# missing class dump instead of refusing it, as the conformance-regressions run does.
export KRUSTY_CLASS_DUMP_COMPILE_MISSING="${KRUSTY_CLASS_DUMP_COMPILE_MISSING:-1}"

# The owned regressions this change adds or modifies, by their path under the repository.
regressions=()
while IFS= read -r file; do
  regressions+=("/$file")
done < <(changed 'tests/box_regressions/*.kt' 'tests/box_regressions/**/*.kt')

# One cargo invocation builds every binary the remaining steps run. Separate invocations per
# package rebuild the krusty library under each package's feature set; one invocation unifies them.
libs=(krusty krusty-native krusty-wasm krusty-jvm)
build=(--lib)
for package in "${libs[@]}"; do build+=(-p "$package"); done
[ "$conformance" = 0 ] || build+=(--test conformance)
[ "${#e2e_modules[@]}" = 0 ] || build+=(--test e2e)
step "building test binaries (${build[*]})"
artifacts="$(mktemp)"
build_test_binaries() {
  budget_rustc_memory
  cargo test --no-run --profile gate "${build[@]}" --message-format=json \
    | tee >(jq -r 'select(.reason == "compiler-message") | .message.rendered // empty' >&2) \
    | jq -r 'select(.reason == "compiler-artifact" and .executable != null)
        | [.target.name, (.target.kind | join(",")), .executable] | @tsv' >"$artifacts"
}
with_build_lock build_test_binaries
binary() { # <target name> <target kind>
  awk -F'\t' -v n="$1" -v k="$2" '$1 == n && $2 == k { path = $3 } END { print path }' "$artifacts"
}

# The CLI (`target/gate/krusty`), built once on demand into KRUSTY_BIN. It is the same cargo
# invocation as the test binaries (same packages, same targets, plus the CLI), not a separate
# `cargo build -p krusty-cli`: building test targets turns on the dev-dependencies' features
# (`test-support` on krusty, `extra_traits` on libc, `std` on once_cell), and a build without them
# is a different compilation of every crate that depends on those, krusty's 910,000-line library
# first among them, so a lone CLI build compiled the compiler a second time. Here every unit is
# already fresh and only the CLI's own crates compile and link. A run that builds no test target
# (no lane, no e2e module) has no feature set to share, and the build is then its own.
build_cli_binary() {
  budget_rustc_memory
  cargo build --profile gate "${build[@]}" -p krusty-cli --bin krusty
}
build_cli() {
  [ -z "${KRUSTY_BIN:-}" ] || return 0
  step "building the CLI (beside the test binaries' units)"
  with_build_lock build_cli_binary
  export KRUSTY_BIN="${CARGO_TARGET_DIR:-$repo_root/target}/gate/krusty"
}

finish_lint

# Clippy compiles the whole workspace in a target of its own, and the test binaries above were
# compiling the same 910,000-line crate: run together, the two rustc processes took the kernel's
# OOM kill on a 16 GB machine even with one job each. So it runs here, once the build is done and
# its rustc is gone, not beside it.
step "clippy baseline on the merge with origin/master (after the build, never beside it)"
clippy_baseline_check() {
  budget_rustc_memory
  (cd "$merge_dir" && just clippy-baseline-check)
}
with_build_lock clippy_baseline_check

# A download that fails does not stop the run: the lib tests that do not need it still run and a
# real failure still shows. The summary line below tells an environment problem from a test failure.
step "downloads the lib tests need"
provision_failed=0
scripts/smoke-provision.sh "$(binary krusty lib)" "$v" || provision_failed=1

step "lib tests"
for package in "${libs[@]}"; do
  lib_bin="$(binary "${package//-/_}" lib)"
  [ -x "$lib_bin" ] || { echo "smoke: no lib test binary for $package" >&2; exit 1; }
  deadline=$KRUSTY_TEST_TIMEOUT_SECONDS
  # The unoptimized harness takes about two minutes on an idle 4-CPU host.
  [ "$package" != krusty ] || deadline="${KRUSTY_SMOKE_LIB_TEST_TIMEOUT_SECONDS:-600}"
  if ! run_with_deadline "$deadline" "$lib_bin" -q; then
    [ "$provision_failed" = 0 ] || echo "smoke: environment: the lib tests failed after a failed download (see the environment lines above); a failure naming that artifact is the environment, not the change" >&2
    exit 1
  fi
done
[ "$provision_failed" = 0 ] || echo "smoke: environment: a download failed (see above) but no lib test needed it" >&2

if [ "${#e2e_modules[@]}" -gt 0 ]; then
  step "changed e2e modules: ${e2e_modules[*]}"
  # An e2e module that spawns the CLI runs the gate build of it, as run-tests.sh passes it.
  build_cli
  run_with_deadline "$KRUSTY_E2E_TIMEOUT_SECONDS" "$(binary e2e test)" "${e2e_modules[@]}"
fi

# CI builds and tests the Build Tools API implementation once per supported Kotlin release, and a
# release's API can differ from the newest one's (an option constructor, a missing option), so a
# change there runs the same packaging for each release.
if [ -n "$(changed 'tools/krusty-build-tools/*' 'scripts/package-build-tools.sh')" ]; then
  build_cli
  packaged="$(mktemp -d)"
  while IFS= read -r release; do
    step "build-tools packaging for Kotlin $release"
    scripts/package-build-tools.sh 0.0.0-smoke "$release" "$KRUSTY_BIN" "$packaged/$release"
  done < <(just kotlin-versions)
  rm -rf "$packaged"
fi

# The Analysis API adapter is a Gradle build whose tests drive real KSP2 sessions, and the fixtures
# under tests/psi_ranges are shared with krusty's parser tests; CI runs it as its own job.
if [ -n "$(changed 'tools/krusty-analysis-api/*' 'tests/psi_ranges/*')" ]; then
  step "analysis-api tests"
  run_with_deadline "${KRUSTY_ANALYSIS_API_TIMEOUT_SECONDS:-1800}" \
    tools/krusty-analysis-api/gradlew --no-daemon -p tools/krusty-analysis-api test
fi

if [ "$conformance" = 0 ]; then
  step "no conformance lane is affected by this change"
  step "passed"
  exit 0
fi
bin="$(binary conformance test)"
# The CLI the non-box corpus drives; without KRUSTY_BIN the corpus test would build it itself,
# inside a parallel job and under a different feature set, and be killed at its deadline.
build_cli

# Every conformance entry CI runs, for the newest Kotlin version first (then the others if it fails), as parallel jobs:
#   <v> <lane>        the sampled corpus slice, then the owned regressions (run_lane)
#   <v> nonbox        scripts/conformance-regressions.sh: the JVM-owned non-box tests, the CLI corpus
#                     and the bytecode corpora against the reference compiler
#   <v> native-focus  scripts/target-conformance-regressions.sh native
#   <v> wasm-focus    scripts/target-conformance-regressions.sh wasm
#   <max> diagnostics the diagnostics test data lane, when the change can move what krusty reports
#                     (see select_diagnostics) or KRUSTY_SMOKE_DIAGNOSTICS=1
# Deadlines and parallelism: see KRUSTY_SMOKE_JOBS and the *_TIMEOUT_SECONDS defaults below.
# A job's output goes to a log that is printed only when the job fails. All jobs run to the end so
# one push fixes every failure the try would have reported.
# The newest version first; the others only when it fails (the failure may be version-specific, or
# fixed for it and not for them) or when KRUSTY_SMOKE_VERSIONS=all (or a list) asks for them.
newest="$(just max-version)"
all_versions="$(just kotlin-versions | tr '\n' ' ')"
case "${KRUSTY_SMOKE_VERSIONS:-}" in
  "") first="$newest" rest="" ;;
  all) first="$newest" rest="$(printf '%s\n' $all_versions | grep -vxF "$newest" | tr '\n' ' ')" ;;
  *) first="$KRUSTY_SMOKE_VERSIONS" rest="" ;;
esac
cores="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN)"
# Every job is itself multi-threaded and several share one machine, so half the cores run at once
# and the deadlines are CI's, not the plain gate's two minutes.
# A conformance job is a test process of 4 to 5.7 GiB resident beside its server JVMs, budgeted at
# the 5632 MiB CI reserves for one (two jobs together peaked at 9.4 GiB), so the parallel jobs are also bounded by what the host (or its container limit) holds, and never below
# one: a small host runs the jobs one after another, not into the kernel's OOM kill.
cpu_jobs=$(( cores / 2 > 2 ? cores / 2 : 2 ))
memory_jobs="$(bash scripts/memory-workers.sh 5632 2048)"
jobs_max="${KRUSTY_SMOKE_JOBS:-$(( memory_jobs < cpu_jobs ? memory_jobs : cpu_jobs ))}"
# Each test process budgets its persistent server JVMs as if it owned the host (the host's memory
# less the larger of 3.5 GiB and two fifths of it), so parallel jobs share that budget between them.
if [ -z "${KRUSTY_SERVER_MEMORY_MIB:-}" ]; then
  total_mib="$(bash scripts/memory-workers.sh --total-mib)"
  server_mib=$(( total_mib - (total_mib * 2 / 5 > 3584 ? total_mib * 2 / 5 : 3584) ))
  export KRUSTY_SERVER_MEMORY_MIB=$(( server_mib / jobs_max > 1536 ? server_mib / jobs_max : 1536 ))
fi
export KRUSTY_CONFORMANCE_TIMEOUT_SECONDS="${KRUSTY_SMOKE_CONFORMANCE_TIMEOUT_SECONDS:-600}"
export KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS="${KRUSTY_SMOKE_TARGET_TIMEOUT_SECONDS:-1800}"
export KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS="${KRUSTY_SMOKE_TARGET_TIMEOUT_SECONDS:-1800}"
# The whole owned-regression inventory is run on every lane. On a cold reference cache each
# regression first runs the target's reference compiler as its oracle (5 to 8 seconds a case), and
# the 2,384 wasm cases took over an hour on a 4-CPU host, so that run has a deadline of its own.
regressions_timeout_seconds="${KRUSTY_SMOKE_REGRESSIONS_TIMEOUT_SECONDS:-7200}"

export KRUSTY_REQUIRE_SERIALIZATION_CONFORMANCE=1
export KRUSTY_KLIB_REFERENCE_CACHE="${KRUSTY_KLIB_REFERENCE_CACHE:-$PWD/target/cache/klib-references}"

# One lane of one version: the sampled corpus slice, then owned regressions. JVM, wasm-js and
# wasm-wasi run every owned regression; their inventory keeps only the ones that apply to the
# release under test. Native runs only the regressions this branch changes, because each
# multi-module one first runs kotlinc-native as its oracle, which takes minutes for the whole set;
# a changed regression outside the release under test selects nothing there. A narrowed run checks
# the expected-failure lists over exactly the cases it scanned.
run_lane() {
  local lane=$1 infix test deadline only
  local regressions_deadline=$regressions_timeout_seconds
  case "$lane" in
    jvm) infix="" test=kotlin_box_ir_jvm_conformance::kotlin_codegen_box_conformance deadline=$KRUSTY_CONFORMANCE_TIMEOUT_SECONDS ;;
    native) infix=NATIVE_ test=kotlin_box_native_conformance::kotlin_codegen_box_native_conformance deadline=$KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS ;;
    wasm-js) infix=WASM_JS_ test=kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_js_conformance deadline=$KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS ;;
    wasm-wasi) infix=WASM_WASI_ test=kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_wasi_conformance deadline=$KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS ;;
    *) echo "smoke: unknown lane: $lane" >&2; return 2 ;;
  esac
  local require=()
  [ -z "$infix" ] || require=("KRUSTY_REQUIRE_${infix}CONFORMANCE=1")
  # The JVM lane also scores byte identity, so a case that newly diverges from kotlinc fails here.
  [ "$lane" != jvm ] || require+=("KRUSTY_JVM_BYTE_REPORT=$logdir/jvm-byte-report-$KRUSTY_LANGUAGE_VERSION")
  # The whole corpus, owned regressions included, as a full run that also finds stale rows.
  if [ "$lane" = jvm ] && [ "$(jvm_scope "$KRUSTY_LANGUAGE_VERSION" "$newest")" = full ]; then
    echo "$lane: the whole corpus, judging byte identity both ways"
    run_with_deadline "${KRUSTY_SMOKE_BYTE_IDENTITY_TIMEOUT_SECONDS:-3600}" env "${require[@]}" \
      "$bin" --exact "$test" --nocapture
    return
  fi
  if [ "$limit" -gt 0 ]; then
    echo "$lane: $limit sampled corpus cases"
    run_with_deadline "$deadline" env "${require[@]}" "KRUSTY_${infix}BOX_LIMIT=$limit" \
      "$bin" --exact "$test" --nocapture
  fi
  if [ "$lane" != native ]; then
    echo "$lane: owned regressions"
    run_with_deadline "$regressions_deadline" env "${require[@]}" "KRUSTY_${infix}BOX_ONLY=/tests/box_regressions/" \
      "$bin" --exact "$test" --nocapture
    return
  fi
  for only in "${regressions[@]}"; do
    echo "$lane: changed regression $only"
    run_with_deadline "$deadline" env "${require[@]}" "KRUSTY_${infix}BOX_ONLY=$only" \
      "$bin" --exact "$test" --nocapture
  done
}

# One job, in its own subshell so its version's environment reaches nothing else.
run_job() {
  local v=$1 kind=$2
  export KRUSTY_LANGUAGE_VERSION="$v" KRUSTY_KOTLINC="${kotlinc_of[$v]}" KRUSTY_KOTLIN_BOX_DIR="${box_of[$v]}"
  case "$kind" in
    nonbox) bash scripts/conformance-regressions.sh "$bin" "$v" ;;
    native-focus) KRUSTY_KOTLIN_NATIVE="${native_of[$v]}" bash scripts/target-conformance-regressions.sh native "$bin" "$v" ;;
    wasm-focus) bash scripts/target-conformance-regressions.sh wasm "$bin" "$v" ;;
    diagnostics) bash scripts/diagnostics-conformance.sh "$bin" "$v" ;;
    native) KRUSTY_KOTLIN_NATIVE="${native_of[$v]}" run_lane native ;;
    *) run_lane "$kind" ;;
  esac
}

logdir="$(mktemp -d "${TMPDIR:-/tmp}/krusty-smoke.XXXXXX")"
declare -A job_pid job_began kotlinc_of box_of native_of
failed=()
order=()

start_job() {
  local name="$1 $2"
  # Count the live jobs rather than keeping a counter: `wait -n` also returns for a child that is
  # not one of the jobs, which let a counter drift below the real number running.
  while [ "$(jobs -rp | wc -l)" -ge "$jobs_max" ]; do sleep 1; done
  # The exit status goes to a file, so the result does not depend on when the job is reaped.
  # The file also records when the job ended, so the report shows how many ran at once.
  ( trap 'echo $? >"$logdir/${name// /_}.rc"; echo $((SECONDS - start)) >"$logdir/${name// /_}.end"' EXIT
    run_job "$1" "$2" ) >"$logdir/${name// /_}.log" 2>&1 &
  job_pid[$name]=$!
  job_began[$name]=$((SECONDS - start))
  order+=("$name")
  step "started: $name ($(jobs -rp | wc -l) of $jobs_max running)"
}

# Provision the given versions, run all their jobs in parallel, and report each result.
run_versions() {
  local v lane name kc bc kn
  order=()
  for v in "$@"; do
    # Each version's exact reference toolchain, provisioned before the jobs share it.
    step "provisioning Kotlin $v"
    # Each step is checked on its own: an assignment's status is not reliably seen by `set -e`.
    kc="$(just kotlinc "$v")" || exit 1
    bc="$(just box-corpus "$v")" || exit 1
    # Every plugin that has a box corpus, as the conformance entries need all of them.
    while read -r plugin; do
      just plugin-corpus "$plugin" "$v" >/dev/null || exit 1
    done < <(just plugin-corpora)
    kotlinc_of[$v]="$kc"
    box_of[$v]="$bc"
    case " $lanes " in
      *" native "*) kn="$(just kotlin-native "$v")" || exit 1; native_of[$v]="$kn"; just platform-libraries "$v" >/dev/null || exit 1 ;;
    esac
  done
  for v in "$@"; do
    for lane in $(version_jobs "$v" "$newest"); do start_job "$v" "$lane"; done
  done
  # A run that scheduled nothing must not read as a pass.
  [ "${#order[@]}" -gt 0 ] || { echo "smoke: no conformance job was scheduled" >&2; exit 1; }
  for name in "${order[@]}"; do
    wait "${job_pid[$name]}" 2>/dev/null || true
    if [ "$(cat "$logdir/${name// /_}.rc" 2>/dev/null)" = 0 ]; then
      step "ok: $name (ran ${job_began[$name]}s to $(cat "$logdir/${name// /_}.end")s)"
    else
      step "FAILED: $name (ran ${job_began[$name]}s to $(cat "$logdir/${name// /_}.end" 2>/dev/null || echo ?)s)"
      failed+=("$name")
      echo "----- $name -----" >&2
      tail -n 80 "$logdir/${name// /_}.log" >&2
    fi
  done
  }

if [ "$diagnostics" != 1 ]; then
  step "diagnostics lane not run: this change cannot move what krusty reports"
elif ! printf '%s\n' $first $rest | grep -qxF "$newest"; then
  echo "smoke: the diagnostics lane runs on Kotlin $newest, which KRUSTY_SMOKE_VERSIONS leaves out: add it, or unset the variable" >&2
  exit 1
fi
run_versions $first
# Only the default falls back; an explicit list runs exactly that list.
if [ "${#failed[@]}" -gt 0 ] && [ -z "${KRUSTY_SMOKE_VERSIONS:-}" ]; then
  rest="$(printf '%s\n' $all_versions | grep -vxF -e "$newest" | tr '\n' ' ')"
  step "newest version failed: checking the other versions too"
fi
[ -z "$rest" ] || run_versions $rest

if [ "${#failed[@]}" -gt 0 ]; then
  printf 'smoke: failed: %s\n' "${failed[@]}" >&2
  exit 1
fi
step "passed"
