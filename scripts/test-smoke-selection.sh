#!/usr/bin/env bash
# Exercise scripts/smoke.sh's lane selection against a disposable repository whose branch deletes,
# renames and edits files. The selection is printed before any check or build runs.
set -euo pipefail

# Hooks export repository-local settings that override even `git -C`. Never let fixture
# commands inherit the calling repository's object store, worktree, or index.
while IFS= read -r variable; do
    unset "$variable"
done < <(git rev-parse --local-env-vars)

# The selection under test must not be overridden by the caller's smoke knobs (a smoke run that
# sets KRUSTY_SMOKE_LANES runs this test through `just lint-tests`).
while IFS= read -r variable; do
    unset "$variable"
done < <(compgen -e | grep '^KRUSTY_SMOKE_' || true)
# Nor by a job count the caller exported: the cases below set their own.
unset CARGO_BUILD_JOBS

source_scripts="$(cd "$(dirname "$0")" && pwd)"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"
git init -q -b master
git config user.name fixture
git config user.email fixture@example.invalid
mkdir -p scripts tests/box_expected_failures/wasm-js-klib tests/box_expected_failures/native-klib \
    tests/box_expected_failures/jvm crates/krusty-wasm/src docs src/plugins/compose src/plugins/parcelize \
    tests/grouped_e2e
cp "$source_scripts/smoke.sh" "$source_scripts/memory-workers.sh" "$source_scripts/test-gate-defaults.sh" "$source_scripts/test-deadline.sh" "$source_scripts/build-lock.sh" "$source_scripts/smoke-lint.sh" \
    "$source_scripts/smoke-preflight.sh" "$source_scripts/require-jdk.sh" \
    "$source_scripts/rustc-memory-budget.sh" scripts/
echo a >tests/box_expected_failures/wasm-js-klib/2.4.21.txt
echo b >tests/box_expected_failures/native-klib/2.4.21.txt
echo c >tests/box_expected_failures/jvm/2.4.21.txt
echo d >crates/krusty-wasm/src/lib.rs
echo e >docs/guide.md
echo 'fn a() {}' >src/plugins/compose/lower.rs
echo 'fn b() {}' >src/plugins/parcelize/lower.rs
echo 'fn c() {}' >src/plugins/registry.rs
echo '// pins a Compose diagnostic' >tests/cli_plugins_e2e.rs
echo '// names no plugin' >tests/unrelated_e2e.rs
echo '// composes a Compose module' >tests/grouped_e2e/compose_case.rs
echo '// Parcelize' >tests/parcelize_shapes_e2e.rs
git add -A
git commit -q -m base

failures=0
fail() {
    echo "FAIL: $*" >&2
    failures=$((failures + 1))
}

# Run the selection for the branch's commits since master.
selection() {
    KRUSTY_SMOKE_PRINT_LANES=1 bash scripts/smoke.sh master
}

expect() {
    local scenario=$1 expected=$2 actual
    actual=$(selection)
    [ "$actual" = "$expected" ] || fail "$scenario: expected '$expected', got '$actual'"
}

reset_branch() {
    git checkout -q master
    git branch -q -D change 2>/dev/null || true
    git checkout -q -b change
}

# The e2e modules a change selects, one per line, before any check or build runs.
e2e_selection() {
    KRUSTY_SMOKE_PRINT_E2E=1 bash scripts/smoke.sh master
}

expect_e2e() {
    local scenario=$1 expected=$2 actual
    actual=$(e2e_selection)
    [ "$actual" = "$expected" ] || fail "$scenario: expected '$expected', got '$actual'"
}

reset_branch
echo more >>docs/guide.md
git commit -q -am docs
expect "a documentation edit selects no lane" ""

reset_branch
git rm -q tests/box_expected_failures/wasm-js-klib/2.4.21.txt
git commit -q -m "delete an expectation list"
expect "a deleted Wasm expectation list selects both Wasm lanes" "wasm-js wasm-wasi"

reset_branch
git mv tests/box_expected_failures/native-klib/2.4.21.txt docs/native-moved.md
git commit -q -m "rename a Native list out of its lane"
expect "a rename out of a Native-owned path selects Native" "native"

reset_branch
git mv docs/guide.md tests/box_expected_failures/jvm/guide.txt
git commit -q -m "rename into a JVM-owned path"
expect "a rename into a JVM-owned path selects JVM" "jvm"

reset_branch
echo conformance >scripts/conformance-regressions.sh
git add scripts/conformance-regressions.sh
git commit -q -m "add a conformance script"
expect "a conformance script selects every lane" "jvm native wasm-js wasm-wasi"

reset_branch
git rm -q crates/krusty-wasm/src/lib.rs
git commit -q -m "delete a Wasm source"
expect "a deleted Wasm crate source selects both Wasm lanes" "wasm-js wasm-wasi"

reset_branch
echo x >>tests/box_expected_failures/native-klib/2.4.21.txt
git commit -q -am "edit a Native list"
git checkout -q master
git checkout -q -b change-merge change
git merge -q --no-ff -m "merge master" master 2>/dev/null || true
expect "a merge of the base adds nothing beyond the edit" "native"

reset_branch
echo more >>src/plugins/compose/lower.rs
git commit -q -am "edit a plugin source"
expect_e2e "a plugin source selects the e2e modules that name the plugin, files and directories alike" \
    "cli_plugins_e2e::
grouped_e2e::"

reset_branch
echo more >>src/plugins/parcelize/lower.rs
git commit -q -am "edit another plugin source"
expect_e2e "the plugin is taken from the changed path, not from a list" "parcelize_shapes_e2e::"

reset_branch
echo more >>src/plugins/registry.rs
git commit -q -am "edit a shared plugin source"
expect_e2e "a source file directly under plugins names no plugin" ""

reset_branch
echo more >>src/plugins/compose/lower.rs
echo '// pins a Compose diagnostic, edited' >>tests/cli_plugins_e2e.rs
git commit -q -am "edit a plugin source and a covering module"
expect_e2e "a module that is both changed and covering is selected once" "cli_plugins_e2e::
grouped_e2e::"

# The JVM lane's corpus scope for "<version> <newest>".
expect_jvm_scope() {
    local scenario=$1 versions=$2 expected=$3 actual
    actual=$(KRUSTY_SMOKE_PRINT_JVM_SCOPE="$versions" bash scripts/smoke.sh master)
    [ "$actual" = "$expected" ] || fail "$scenario: expected '$expected', got '$actual'"
}

reset_branch
expect_jvm_scope "the newest version runs the whole corpus for byte identity" "2.4.21 2.4.21" full
expect_jvm_scope "an older version runs the sample" "2.4.20 2.4.21" sampled
KRUSTY_SMOKE_BYTE_IDENTITY=0 expect_jvm_scope "the byte-identity run can be turned off" \
    "2.4.21 2.4.21" sampled

# The memory a build's compiles share: what the machine has free when it starts, less 1 GiB for
# cargo and the checks beside it. A caller's own figure is kept.
machine_root="$fixture/machine"
mkdir -p "$machine_root/proc"
printf 'processor\t: 0\n\n' >"$machine_root/proc/cpuinfo"
unset KRUSTY_RUSTC_MEMORY_MIB
expect_rustc_memory() {
    local scenario=$1 available_kib=$2 expected=$3 actual
    printf 'MemTotal:       16357892 kB\nMemAvailable:   %s kB\n' "$available_kib" >"$machine_root/proc/meminfo"
    actual=$(MEMORY_WORKERS_ROOT=$machine_root KRUSTY_SMOKE_PRINT_RUSTC_MEMORY=1 bash scripts/smoke.sh master)
    [ "$actual" = "$expected" ] || fail "$scenario: expected '$expected' MiB, got '$actual'"
}
expect_rustc_memory "an idle 16 GiB host" 15990000 14591
expect_rustc_memory "a host that other builds share" 5242880 4096
expect_rustc_memory "a full host still has a budget" 100000 1
actual=$(KRUSTY_RUSTC_MEMORY_MIB=2000 MEMORY_WORKERS_ROOT=$machine_root KRUSTY_SMOKE_PRINT_RUSTC_MEMORY=1 bash scripts/smoke.sh master)
[ "$actual" = 2000 ] || fail "an explicit KRUSTY_RUSTC_MEMORY_MIB is kept: got '$actual'"

# Smoke builds keep no incremental state unless the caller asks for it.
actual=$(env -u CARGO_INCREMENTAL KRUSTY_SMOKE_PRINT_INCREMENTAL=1 bash scripts/smoke.sh master)
[ "$actual" = 0 ] || fail "smoke builds without incremental state: got '$actual'"
actual=$(CARGO_INCREMENTAL=1 KRUSTY_SMOKE_PRINT_INCREMENTAL=1 bash scripts/smoke.sh master)
[ "$actual" = 1 ] || fail "an explicit CARGO_INCREMENTAL is kept: got '$actual'"

# Smoke builds the unit-test harness unoptimized unless the caller asks otherwise.
actual=$(env -u KRUSTY_HARNESS_OPT_LEVEL KRUSTY_SMOKE_PRINT_HARNESS_OPT_LEVEL=1 bash scripts/smoke.sh master)
[ "$actual" = 0 ] || fail "smoke builds the harness unoptimized: got '$actual'"
actual=$(KRUSTY_HARNESS_OPT_LEVEL=2 KRUSTY_SMOKE_PRINT_HARNESS_OPT_LEVEL=1 bash scripts/smoke.sh master)
[ "$actual" = 2 ] || fail "an explicit harness optimization is kept: got '$actual'"

# The diagnostics lane runs for every change that can alter what krusty reports, not only for one
# that edits its expectations: the merge queue runs it for all of them.
expect_diagnostics() {
    local scenario=$1 path=$2 expected=$3 actual
    reset_branch
    mkdir -p "$(dirname "$path")"
    echo changed >>"$path"
    git add -A
    git commit -q -m "$scenario"
    actual=$(KRUSTY_SMOKE_PRINT_DIAGNOSTICS=1 bash scripts/smoke.sh master)
    [ "$actual" = "$expected" ] || fail "$scenario: diagnostics lane expected $expected, got '$actual'"
}
expect_diagnostics "the checker" src/resolve/calls.rs 1
expect_diagnostics "the classpath the checker reads" src/jvm/jvm_libraries.rs 1
expect_diagnostics "a core crate" crates/krusty-core/src/names.rs 1
expect_diagnostics "the JVM backend" crates/krusty-jvm/src/lib.rs 1
expect_diagnostics "a dependency" Cargo.lock 1
expect_diagnostics "its expectations" tests/diagnostics_false_accepts/jvm/2.4.21.txt 1
expect_diagnostics "its test" tests/kotlin_diagnostics_jvm_conformance.rs 1
expect_diagnostics "the Native backend" crates/krusty-native/src/lib.rs 0
expect_diagnostics "the KLIB lowering" src/klib_lowering/lib.rs 0
expect_diagnostics "a box expectation" tests/box_expected_failures/jvm/2.4.21.txt 0
expect_diagnostics "documentation" docs/guide.md 0
actual=$(KRUSTY_SMOKE_DIAGNOSTICS=1 KRUSTY_SMOKE_PRINT_DIAGNOSTICS=1 bash scripts/smoke.sh master)
[ "$actual" = 1 ] || fail "KRUSTY_SMOKE_DIAGNOSTICS=1 forces the lane: got '$actual'"

# The conformance jobs of one version. A change that selects no box lane still runs the diagnostics
# lane it selects.
expect_jobs() {
    local scenario=$1 path=$2 versions=$3 expected=$4 actual
    reset_branch
    mkdir -p "$(dirname "$path")"
    echo changed >>"$path"
    git add -A
    git commit -q -m "$scenario"
    actual=$(KRUSTY_SMOKE_PRINT_JOBS="$versions" bash scripts/smoke.sh master | tr '\n' ' ')
    [ "$actual" = "$expected" ] || fail "$scenario: expected '$expected', got '$actual'"
}
expect_jobs "a change of supported releases" kotlin-versions "2.4.21 2.4.21" "diagnostics "
expect_jobs "the same on an older release" kotlin-versions "2.4.20 2.4.21" ""
expect_jobs "a checker change" src/resolve/calls.rs "2.4.21 2.4.21" \
    "jvm native wasm-js wasm-wasi nonbox native-focus wasm-focus diagnostics "
expect_jobs "documentation alone" docs/guide.md "2.4.21 2.4.21" ""

# The lint list is read from the merge with origin/master, so a branch behind master runs master's
# checks, never a list naming a script the merged tree no longer has.
git checkout -q master
git branch -q -D change
printf 'lint_job "removed on master" scripts/check-old.sh\n' >scripts/smoke-lint-checks.sh
git add scripts/smoke-lint-checks.sh
git commit -q -m "a lint list"
git checkout -q -b change
echo more >>docs/guide.md
git commit -q -am docs
git checkout -q master
printf 'lint_job "added on master" scripts/check-new.sh\n' >scripts/smoke-lint-checks.sh
git commit -q -am "another lint list"
git update-ref refs/remotes/origin/master master
git checkout -q change
actual=$(KRUSTY_SMOKE_PRINT_LINT=1 bash scripts/smoke.sh master 2>/dev/null)
[ "$actual" = "added on master" ] || fail "the lint list is the merged tree's: got '$actual'"

[ "$failures" -eq 0 ] || exit 1
echo "smoke selection tests passed"
