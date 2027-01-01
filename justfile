# krusty build-system entrypoint.
#
# `just` is the build-system interface CI and contributors share. `just ci` runs lint and coverage
# locally; CI runs those same two recipes on independent runners to keep lint off the critical path.
#
#   just            list recipes
#   just ci         PR gate: lint + coverage
#   just lint       fmt-check + clippy-baseline-check (fails on NEW clippy findings)
#   just fmt        apply rustfmt
#   just clippy-baseline   refreeze the accepted clippy findings (clippy-baseline.tsv)
#   just legacy-baseline   lower legacy-baseline.tsv to the current legacy surface
#   just test       full test suite (optionally `just test -- <args>`)
#   just test-all   suite against every supported Kotlin version, in parallel
#   just kotlinc    download+unpack the reference kotlinc dist; prints bin path
#   just kotlin-native download+unpack the matching Kotlin/Native distribution; prints root path
#   just klib-semantics exercise the common KLIB metadata decoder against that distribution
#   just box-corpus clone+cache the Kotlin codegen/box corpus; prints box dir
#   just conformance       print box-suite conformance "<pct> <passed> <applicable>" (stderr: JVM bytes)
#   just profile-box [filter]  profile compiler-only box cases; writes target/flamegraph.svg
#   just install-hooks    lefthook install, plus the outcome-manifest merge driver
#   just version          krusty release version, e.g. 2.4.20-build.3
#   just max-version      highest supported Kotlin reference version (release base)
#   just build-number V   build number for reference version V (resets per version)
#   just supported-kotlin comma list of supported Kotlin reference versions
#   just kotlin-versions  supported Kotlin reference versions, one per line
#   just matrix-json      JSON array of the supported versions (CI test matrix)
#   just build-release [target]
#   just package <target>

set shell := ["bash", "-uc"]

mod push

manifest := "kotlin-versions"

# List available recipes.
default:
    @just --list

# === PR gate: one local command for the two independently scheduled CI jobs ===
# Own tests run once under coverage. Conformance is not here: the workflow builds
# that binary once, runs the box suite for every supported Kotlin version, and
# runs every other test in the binary for every supported Kotlin version.
ci: lint coverage-gate

# Lint gate (enforced locally + in CI + by the pre-commit hook): formatting must be clean, and
# clippy must introduce NO new findings beyond the frozen baseline (clippy-baseline.tsv). Existing
# findings are tolerated; any new one fails. Identical behaviour everywhere — it's plain cargo + sh.
lint: lint-tests fmt-check legacy-baseline-check clippy-baseline-check

# The scripts' own tests, split from `lint` so scripts/smoke.sh can run them beside the checks.
lint-tests: attribution-tests smoke-selection-tests smoke-preflight-tests smoke-lint-tests build-lock-tests smoke-provision-tests versioning-tests runner-profile-tests memory-workers-tests rustc-without-pipelining-tests rustc-memory-admission-tests quiet-test-binary-tests collect-reports-tests require-checks-tests workflow-expressions-tests report-sarif-tests run-jvm-build-tests release-tests legacy-ratchet-tests reference-cache-tests superseded-cache-tests outcome-set-merge-tests kotlinc-cache-tests clippy-findings-tests target-hygiene-tests

# The harness's target-dir hygiene: pruning of old incremental sessions.
target-hygiene-tests:
    bash scripts/test-target-hygiene.sh

# The incremental kotlinc output cache delta extractor and merger tests.
kotlinc-cache-tests:
    python3 scripts/test-kotlinc-cache-delta.py

# The CI step that drops kotlinc reference inventories no recent run read, before master saves them.
reference-cache-tests:
    bash scripts/test-prune-reference-cache.sh

# The cache merge's removal of the generations a newly saved cache entry supersedes.
superseded-cache-tests:
    bash scripts/test-drop-superseded-caches.sh

# The attribution check's removal of the footer an integration appends to pull request text and
# comments.
attribution-tests:
    bash scripts/test-check-attribution.sh
    bash scripts/test-strip-comment-footers.sh

# Clippy findings: a finding in an unchanged member is reported again, a dependency is not re-linted.
clippy-findings-tests:
    bash scripts/test-clippy-findings.sh

# The smoke check's up-front checks, against disposable clones and stand-in tools.
smoke-preflight-tests:
    bash scripts/test-smoke-preflight.sh

# The smoke check's lint jobs, against stand-in checks.
smoke-lint-tests:
    bash scripts/test-smoke-lint.sh

# The smoke check's lane selection, against a disposable repository with deleted and renamed paths.
smoke-selection-tests:
    bash scripts/test-smoke-selection.sh

# The smoke check's download step, with stand-ins for the downloads.
smoke-provision-tests:
    bash scripts/test-smoke-provision.sh

# The smoke check's machine-wide build lock, with stand-in builds (no cargo).
build-lock-tests:
    bash scripts/test-build-lock.sh

# Cheap release-version contracts, without a compiler build or reference-toolchain download.
versioning-tests:
    bash scripts/test-versioning.sh
    bash scripts/test-sort-kotlin-versions.sh
    bash scripts/test-reference-toolchain.sh
    bash scripts/test-install-maven.sh
    bash scripts/test-install-bazelisk.sh
    bash scripts/test-check-intellij-patch.sh
    bash scripts/test-provision-jdks.sh
    bash scripts/test-provision-plugin-jars.sh

# The CI runner profile's machine and contention report, against stand-in /proc and /sys trees.
runner-profile-tests:
    bash scripts/test-runner-profile.sh
    python3 scripts/oss-corpus/test_hotspots.py
    python3 scripts/test-ci-hotspots.py

# The test worker count bounded by memory, against stand-in /proc trees.
memory-workers-tests:
    bash scripts/test-memory-workers.sh

# The rustc wrapper that holds a crate's dependents until it has finished, against a stand-in rustc.
rustc-without-pipelining-tests:
    bash scripts/test-rustc-without-pipelining.sh

# The wrapper that holds a compile back until its memory fits, with stand-in compilers.
rustc-memory-admission-tests:
    bash scripts/test-rustc-memory-admission.sh

# A test binary's CI log: progress while it runs, every failure in full, no passing-test lines.
quiet-test-binary-tests:
    bash scripts/test-quiet-test-binary.sh

# The last step before a job uploads its JUnit and SARIF reports.
collect-reports-tests:
    bash scripts/test-collect-reports.sh

# The summary step of a job whose checks run on with continue-on-error.
require-checks-tests:
    bash scripts/test-require-checks.sh

# Status functions outside `if:`, which make GitHub reject the whole workflow.
workflow-expressions-tests:
    bash scripts/test-check-workflow-expressions.sh

# The SARIF report of the lint checks that only print what they reject.
report-sarif-tests:
    bash scripts/test-report-sarif.sh
    bash scripts/test-lint-sarif.sh
    bash scripts/test-fmt-sarif.sh

# The wrapper that reports a Gradle or Maven build's compile errors as SARIF.
run-jvm-build-tests:
    bash scripts/test-run-jvm-build.sh

# The release job's signing key id selection, against keys generated in a throwaway keyring, its
# Maven Central upload, against a stand-in Gradle build and Central Portal, and the Gradle wrapper
# check it depends on, against stand-in published checksums.
release-tests:
    node --test scripts/test-release-build-progress.cjs
    python3 scripts/test-format-release-notes.py
    bash scripts/test-signing-key-id.sh
    bash scripts/test-sign-release-checksums.sh
    bash scripts/test-publish-release-signing-key.sh
    python3 scripts/test-package-release-badges.py
    bash scripts/test-publish-maven-central.sh
    bash scripts/test-check-gradle-wrappers.sh
    bash scripts/test-check-binary-files.sh
    bash scripts/test-check-third-party-notices.sh
    bash scripts/test-dependency-notices.sh
    bash scripts/test-just-without-rust.sh
    bash scripts/test-check-cache-writers.sh

# Run the LSP package without coverage instrumentation.
test-lsp:
    cargo test --profile gate -p krusty-lsp --all-targets

# rustfmt must be clean (the repo is fully formatted; `just fmt` fixes any drift). The e2e target
# declares its `tests/*_e2e.rs` modules through a macro, which `cargo fmt` does not follow, so those
# files are passed to rustfmt directly. So are the modules the Native conformance test declares
# from tests/kotlin_box_native_conformance/ the same way.
fmt-check:
    #!/usr/bin/env bash
    set -euo pipefail
    # scripts/fmt-sarif.sh passes the output through and reports each file to reformat (pipefail keeps rustfmt's status).
    cargo fmt --all --check | bash scripts/fmt-sarif.sh
    rustfmt --edition 2021 --check tests/*_e2e.rs tests/kotlin_box_native_conformance/*.rs | bash scripts/fmt-sarif.sh

# Apply rustfmt across the workspace.
fmt:
    cargo fmt --all
    rustfmt --edition 2021 tests/*_e2e.rs tests/kotlin_box_native_conformance/*.rs

# Emit current clippy findings as a stable, line-number-independent fingerprint set:
#   <count><TAB><file><TAB><message>   (one per file+message, so a new occurrence bumps the count)
clippy-findings:
    bash scripts/clippy-findings.sh

# Freeze the current clippy findings as the accepted baseline. Run after intentionally fixing (or
# knowingly accepting) findings; commit the updated clippy-baseline.tsv.
clippy-baseline:
    @just clippy-findings > clippy-baseline.tsv
    @echo "wrote clippy-baseline.tsv ($(wc -l < clippy-baseline.tsv) entries)"

# Fail if clippy reports any finding not already frozen in the baseline (new file+message, or a
# higher count for an existing one). This is what blocks NEW issues while tolerating existing ones.
clippy-baseline-check:
    #!/usr/bin/env bash
    set -euo pipefail
    base="clippy-baseline.tsv"
    [ -f "$base" ] || { echo "missing $base — run 'just clippy-baseline'" >&2; exit 1; }
    messages="$(mktemp)" new="$(mktemp)"
    trap 'rm -f "$messages" "$new"' EXIT
    cur="$(KRUSTY_CLIPPY_MESSAGES="$messages" just clippy-findings)"
    fail=0
    while IFS=$'\t' read -r cnt file msg; do
        [ -z "${file:-}" ] && continue
        b=$(awk -F'\t' -v f="$file" -v m="$msg" '$2==f && $3==m {print $1}' "$base")
        b=${b:-0}
        if [ "$cnt" -gt "$b" ]; then
            echo "NEW clippy finding ($cnt > $b allowed) — $file: $msg" >&2
            printf '%s\t%s\n' "$file" "$msg" >>"$new"
            fail=1
        fi
    done <<< "$cur"
    if [ "$fail" -ne 0 ]; then
        scripts/sarif-report.sh clippy "$messages" "$new"
        echo "clippy: new findings beyond baseline. Fix them, or 'just clippy-baseline' if intentional." >&2
        exit 1
    fi
    echo "clippy: no new findings beyond baseline"

# The legacy surface the resolution-engine migration deletes may only shrink. A ratcheted entry
# point gaining a use, `fn select_*` gaining a definition, or the signature bridge gaining a line
# fails here.
# Fail when legacy-baseline.tsv's legacy surface grows.
legacy-baseline-check:
    bash scripts/legacy-ratchet.sh check

# Run after deleting legacy surface. It never raises a row: an increase is a hand edit that review
# has to accept.
# Lower legacy-baseline.tsv to the current legacy surface.
legacy-baseline:
    bash scripts/legacy-ratchet.sh tighten

# Test the legacy-surface ratchet against a disposable repository.
legacy-ratchet-tests:
    bash scripts/test-legacy-ratchet.sh

# Test the outcome-manifest merge driver against a disposable repository.
outcome-set-merge-tests:
    bash scripts/test-outcome-set-merge.sh

# Register the outcome-manifest merge driver (.gitattributes `merge=sorted-set`) in this clone's
# git config; git reads merge drivers only from local config. A checkout that predates the driver
# script merges those files line by line.
install-merge-drivers:
    git config merge.sorted-set.name "outcome manifest set merge"
    git config merge.sorted-set.driver 'if test -f scripts/outcome-set-merge.sh; then bash scripts/outcome-set-merge.sh %O %A %B; else git merge-file -L ours -L base -L theirs %A %O %B; fi'

# Full test suite through the canonical self-provisioning harness.
test *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    ./run-tests.sh {{ARGS}}

# The whole suite MINUS the slow external-corpus suites (kotlin box corpus, serialization/ksp
# conformance) — the same set coverage measures. A quick dev inner-loop check; the full suite runs
# in CI via `just test-all`.
test-fast:
    #!/usr/bin/env bash
    set -euo pipefail
    export KRUSTY_TEST_EXCLUDE="conformance"
    ./run-tests.sh

# Pre-push smoke check (scripts/smoke.sh): attribution and outcome lists, rustfmt and the baselines,
# one build of the test binaries, lib tests, the changed e2e modules, and a sampled box slice plus
# the owned regressions on the lanes the change can affect. BASE is the PR's base: master, the parent
# PR's branch, or the branch's own remote head to check only unpushed commits.
smoke BASE="origin/master":
    bash scripts/smoke.sh "{{BASE}}"

# Run ONLY the Kotlin box/codegen conformance suite, plain (no coverage instrumentation) — the
# "conformance without coverage" half of the pre-push gate. Provisions kotlinc + corpus via the
# harness. The suite is internally rayon-parallel, so it uses all cores on its own.
conformance-plain:
    just conformance

# Sample compiler CPU time for the box corpus and write an interactive flamegraph. An optional path
# substring focuses one case, for example: `just profile-box ranges/contains/generated/arrayIndices.kt`.
profile-box FILTER="":
    KRUSTY_NO_RUN=1 KRUSTY_FLAMEGRAPH=1 KRUSTY_BOX_ONLY="{{FILTER}}" ./run-tests.sh --test conformance kotlin_codegen_box_conformance -- --nocapture

# Run the whole external/reference conformance binary without coverage instrumentation. `just ci`
# does not call this. CI builds the binary once and runs both target box suites and every other test
# for every supported version (see .github/workflows/ci.yml). Keep the memory-heavy JVM and Native
# corpus tests isolated, then run every other conformance test in a fresh process. The Native lane
# compiles, links and runs every accepted case once under its dedicated suite-wide deadline
# (`scripts/native-conformance-run.sh`), and each Wasm lane the same way under Node.js
# (`scripts/box-lane-run.sh`). The final independent JVM-backed tests are threaded (capped
# at 4 — each thread can hold a compiler-server/runner JVM) instead of serializing ~40 tests.
conformance-all-plain:
    just conformance
    just native-conformance-run "$(just conformance-bin)" "$(just max-version)"
    just native-conformance-regressions "$(just conformance-bin)" "$(just max-version)"
    just wasm-conformance-run wasm-js "$(just conformance-bin)" "$(just max-version)"
    just wasm-conformance-run wasm-wasi "$(just conformance-bin)" "$(just max-version)"
    just wasm-conformance-regressions "$(just conformance-bin)" "$(just max-version)"
    ./run-tests.sh --test conformance -- --skip kotlin_codegen_box_conformance --skip kotlin_box_native_conformance:: --skip kotlin_box_wasm_conformance:: --test-threads=$(n=$(nproc 2>/dev/null || sysctl -n hw.ncpu); [ "$n" -gt 4 ] && n=4; echo $n)

# Run all conformance tests for one runtime-selected Kotlin version. The shared Cargo target avoids
# per-version rebuilds; the reference compiler and corpus are provisioned on demand.
conformance-one VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{VERSION}}"
    kc_var="KRUSTY_KOTLINC_${v//[.-]/_}"
    kc="${!kc_var:-}"
    vendored="$PWD/target/cache/kotlinc/$v/kotlinc/bin/kotlinc"
    [ -z "$kc" ] && [ -x "$vendored" ] && kc="$vendored"
    [ -z "$kc" ] && kc="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
    export KRUSTY_LANGUAGE_VERSION="$v"
    export KRUSTY_KOTLINC="$kc"
    export KRUSTY_KOTLIN_BOX_DIR="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$v")}"
    export KRUSTY_KOTLIN_NATIVE="${KRUSTY_KOTLIN_NATIVE:-$(just kotlin-native "$v")}"
    just platform-libraries "$v" >/dev/null
    bin="$(just conformance-bin)"
    just conformance-run "$bin" "$v"
    bash scripts/native-conformance-run.sh "$bin"
    bash scripts/target-conformance-regressions.sh native "$bin" "$v"
    bash scripts/box-lane-run.sh wasm-js "$bin"
    bash scripts/box-lane-run.sh wasm-wasi "$bin"
    export KRUSTY_DEPS_CACHE="${KRUSTY_DEPS_CACHE:-$PWD/target/cache/krusty-deps}"
    bash scripts/target-conformance-regressions.sh wasm "$bin" "$v"
    conf_threads="$(nproc 2>/dev/null || sysctl -n hw.ncpu)"; [ "$conf_threads" -gt 4 ] && conf_threads=4
    ./run-tests.sh --test conformance -- --skip kotlin_codegen_box_conformance --skip kotlin_box_native_conformance:: --skip kotlin_box_wasm_conformance:: --test-threads="$conf_threads"

# Measure test coverage — regions, functions, lines and BRANCHES — via LLVM source-based coverage
# (nightly, `-Zcoverage-options=branch`). Runs an instrumented build + the own suite in parallel and
# writes target/coverage/{full,summary}.json. External corpus/conformance suites are excluded.
coverage:
    scripts/coverage.sh

# Enforce coverage >= the committed master baseline (coverage-baseline.json). Fails if any metric
# regresses. This is the coverage half of the enforcing git-hook gate; run it locally the same way.
coverage-gate:
    scripts/coverage-gate.sh

# Re-measure and overwrite coverage-baseline.json. Run only for an intentional coverage change, and
# commit the refreshed baseline with it.
coverage-bless:
    scripts/coverage-bless.sh

# Perturbation / mutation testing (test-QUALITY, not coverage): mutate the code and check a test
# fails. A SURVIVING mutant is code that no test kills — a coverage gap, or a test that asserts
# nothing. Run occasionally, not per-commit: each mutant rebuilds + reruns the suite, so it is slow.
# With no args it mutates only the diff vs origin/master (recent work — tractable); pass cargo-mutants
# args to scope otherwise, e.g. `just mutants -f src/resolve.rs`. Needs `cargo install cargo-mutants`.
mutants *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    export PATH="$HOME/.cargo/bin:$PATH"
    v="$(just max-version)"
    export KRUSTY_KOTLINC="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    export KRUSTY_KOTLIN_BOX_DIR="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$v")}"
    set -- {{ARGS}}
    if [ "$#" -eq 0 ]; then
        mkdir -p target
        base="$(git rev-parse -q --verify origin/master >/dev/null 2>&1 && echo origin/master || echo HEAD~1)"
        git diff "$base"...HEAD > target/mutants.diff
        if [ ! -s target/mutants.diff ]; then
            echo "mutants: no diff vs $base — pass a scope, e.g. 'just mutants -f src/resolve.rs'" >&2
            exit 0
        fi
        set -- --in-diff target/mutants.diff
    fi
    cargo mutants "$@"

# Download + unpack the reference Kotlin compiler distribution into one self-contained dir
# (target/cache/kotlinc/<ver>/), and print the path to its `bin/kotlinc`. Idempotent — a no-op once unpacked
# (so it's cheap to cache). This is the reference toolchain the differential harness validates
# against; its `lib/kotlin-stdlib.jar` is also what the box e2e tests put on the runtime classpath.
kotlinc VERSION=`just max-version`:
    @scripts/provision-kotlinc.sh "{{VERSION}}" "$PWD/target/cache/kotlinc/{{VERSION}}"

# Make krusty's platform libraries (its direct-mode builds of Kotlin/Native's `platform.*` interop
# libraries) for one release into target/cache/platform-libraries/<release>/<target>/, where the
# compiler and the tests find them. They are made from the distribution's `.def` files by the krusty
# this checkout builds, and are never checked in. Made again whenever the krusty binary or the script that
# makes them changes (a recorded digest of both), so a changed generator never leaves stale libraries.
platform-libraries VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    # KRUSTY_BIN names a krusty binary built elsewhere (CI's tool-bins artifact), so a job that
    # already has one never compiles the compiler again just to make libraries.
    if [ -n "${KRUSTY_BIN:-}" ]; then
      krusty="$KRUSTY_BIN"
      [ -x "$krusty" ] || { echo "KRUSTY_BIN $krusty is not an executable krusty" >&2; exit 1; }
    else
      cargo build --profile gate -p krusty-cli --bin krusty
      krusty="$PWD/target/gate/krusty"
    fi
    out="$PWD/target/cache/platform-libraries"
    stamp="$out/{{VERSION}}/.made"
    digest="$(cat "$krusty" scripts/platform-libraries.sh | sha256sum | cut -d' ' -f1)"
    # What makes the libraries, recorded beside them: a reader refuses libraries recorded with
    # another generator, so a stamp that predates the record is made again too.
    generator="$("$krusty" cinterop -Xgenerator-identity)"
    if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$digest" ] \
        && [ "$(cat "$out/{{VERSION}}/.generator" 2>/dev/null)" = "$generator" ]; then
      echo "$out/{{VERSION}}"
      exit 0
    fi
    root="$(just kotlin-native "{{VERSION}}")"
    rm -rf "$out/{{VERSION}}"
    KRUSTY_LANGUAGE_VERSION="{{VERSION}}" scripts/platform-libraries.sh make "{{VERSION}}" "$krusty" "$root" "$out" >&2
    echo "$generator" > "$out/{{VERSION}}/.generator"
    echo "$digest" > "$stamp"
    echo "$out/{{VERSION}}"

# Regenerate krusty's copy of one kotlinc release's argument table, language feature table and
# diagnostic names from that release's distribution (crates/krusty-cli/src/kotlinc_arguments/releases/<ver>.tsv,
# crates/krusty-core/src/features/releases/<ver>.{features,language-versions}.tsv and src/diag/releases/<ver>.diagnostics.tsv). The conformance e2e test fails
# until the table each release reads equals what the provisioned compiler declares. A release keeps a
# file only where it differs from the newest recorded release below it, which it otherwise reads.
kotlinc-arguments VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    lib="$(dirname "$(dirname "$(just kotlinc "{{VERSION}}")")")/lib"
    # A release records a table only where it differs from the one it would otherwise inherit:
    # the newest recorded release below it.
    dump() {
        local main="$1" releases="$2" suffix="$3" own previous
        own="$releases/{{VERSION}}$suffix"
        java -cp "$lib/kotlin-compiler.jar:$lib/kotlin-stdlib.jar" \
            "scripts/kotlinc-arguments/$main.java" > "$own"
        previous=$(find "$releases" -maxdepth 1 -name "*$suffix" -printf '%f\n' |
            sed -nE "s/^([0-9]+\\.[0-9]+\\.[0-9]+(-RC[1-9][0-9]*|-RC|-Beta[1-9][0-9]*)?)${suffix//./\\.}\$/\\1/p" |
            { cat; echo "{{VERSION}}"; } | bash scripts/sort-kotlin-versions.sh |
            awk -v version="{{VERSION}}" '$0 == version { exit } { previous = $0 } END { print previous }')
        if [ -n "$previous" ] && cmp -s "$own" "$releases/$previous$suffix"; then
            rm "$own"
        fi
    }
    dump DumpKotlincArguments crates/krusty-cli/src/kotlinc_arguments/releases .tsv
    dump DumpLanguageFeatures crates/krusty-core/src/features/releases .features.tsv
    dump DumpLanguageVersions crates/krusty-core/src/features/releases .language-versions.tsv
    dump DumpDiagnosticNames src/diag/releases .diagnostics.tsv

# Provision the Kotlin/Native distribution whose stdlib KLIB supplies the real metadata format.
# The extracted root is versioned and cached beside the JVM compiler distribution.
kotlin-native VERSION=`just max-version`:
    @scripts/kotlin-native.sh "{{VERSION}}" "$PWD/target/cache/kotlin-native"

# Focused local KLIB check: this recipe provisions the distribution and turns absence or an
# undecodable fragment into a failure. Ordinary CI runs the same decoder, value-class and
# kotlinc-native oracle coverage in its maximum-version Native conformance row.
klib-semantics VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    root="$(just kotlin-native "{{VERSION}}")"
    # KLIB semantics read the Native distribution only, never the box or CLI corpus.
    KRUSTY_KOTLIN_NATIVE="$root" KRUSTY_REQUIRE_KLIB=1 KRUSTY_REQUIRE_KOTLIN_NATIVE=1 \
      KRUSTY_CLASS_DUMP_COMPILE_MISSING=1 KRUSTY_PROVISION_BOX_CORPUS=0 \
      ./run-tests.sh --test e2e -- klib_ --nocapture
    KRUSTY_KOTLIN_NATIVE="$root" KRUSTY_REQUIRE_KLIB=1 KRUSTY_REQUIRE_KOTLIN_NATIVE=1 \
      KRUSTY_CLASS_DUMP_COMPILE_MISSING=1 KRUSTY_PROVISION_BOX_CORPUS=0 \
      ./run-tests.sh --test e2e -- value_class_declaration_e2e --nocapture
    KRUSTY_KOTLIN_NATIVE="$root" KRUSTY_REQUIRE_KLIB=1 KRUSTY_REQUIRE_KOTLIN_NATIVE=1 \
      KRUSTY_CLASS_DUMP_COMPILE_MISSING=1 KRUSTY_PROVISION_BOX_CORPUS=0 \
      ./run-tests.sh --test e2e -- \
        native_value_classes_e2e::a_value_class_needs_no_jvm_inline_on_native --nocapture
    KRUSTY_KOTLIN_NATIVE="$root" KRUSTY_REQUIRE_KLIB=1 \
      ./run-tests.sh --lib klib_

# Provision the Kotlin codegen/box conformance corpus into one cached dir (target/cache/box-corpus/<ver>/) and
# print the path to compiler/testData/codegen/box. The same checkout carries the command-line corpus,
# compiler/testData/cli, and the diagnostics test data, compiler/testData/diagnostics, beside it. Blobless + sparse clone of just that directory at
# the matching tag — small and idempotent (no-op once present, cheap to cache). Mirrors `kotlinc`:
# the conformance test FAILS (not skips) without it, so the harness provisions it rather than
# silently skipping. The same checkout carries JetBrains' mock JDK,
# which every box test without `// FULL_JDK` compiles against; a cache that predates it gains it
# through `sparse-checkout add` instead of counting as complete.
box-corpus VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    ver="{{VERSION}}"
    root="$PWD/target/cache/box-corpus/$ver"
    box="$root/compiler/testData/codegen/box"
    # Git hooks export repository-local GIT_* variables. Without clearing them, `git -C "$root"`
    # still operates on the outer krusty worktree and can replace its sparse-checkout definition.
    while read -r name; do unset "$name"; done < <(git rev-parse --local-env-vars)
    # The mock JDK's directory at this tag (KtTestUtil.findMockJdkRtJar): JetBrains moved it from
    # compiler/testData/mockJDK to third-party/mockJDKs/mockJDK. Exactly one exists per tag; print
    # nothing when the checkout cannot name one. `cat-file -t HEAD:<path>` is stable across git
    # releases, unlike `ls-tree` pathspec matching.
    mock_dir_at_tag() {
        local found=()
        local dir
        for dir in third-party/mockJDKs/mockJDK/jre/lib compiler/testData/mockJDK/jre/lib; do
            if [ "$(git -C "$root" cat-file -t "HEAD:$dir" 2>/dev/null)" = tree ]; then
                found+=("$dir")
            fi
        done
        if [ "${#found[@]}" -eq 1 ]; then printf '%s\n' "${found[0]}"; fi
    }
    clone_corpus() {
        echo "cloning Kotlin codegen/box corpus (v${ver})…" >&2
        rm -rf "$root"
        git clone --depth 1 --filter=blob:none --sparse --branch "v${ver}" \
            https://github.com/JetBrains/kotlin.git "$root" >&2 \
            || { echo "failed to clone JetBrains/kotlin v${ver}" >&2; rm -rf "$root"; exit 1; }
        mock_dir="$(mock_dir_at_tag)"
        [ -n "$mock_dir" ] \
            || { echo "JetBrains/kotlin v${ver} has no single mock JDK directory" >&2; exit 1; }
        # Keep cone mode: a fresh sparse clone checks out the repository-root files that cone mode
        # owns. Switching to non-cone while excluding them can leave those paths in place and abort
        # the update before the requested corpus directory is materialized.
        git -C "$root" sparse-checkout set compiler/testData/codegen/box "$mock_dir" $cli_dirs $bytecode_dirs "${selection_dirs[@]}" >&2
    }
    # Kotlin's command-line test corpus (`.args`/`.out` pairs) and the third-party annotation
    # sources some of its cases put on the classpath; kotlin_cli_jvm_conformance runs it. Its
    # diagnostics test data, which kotlin_diagnostics_jvm_conformance scores by false accepts.
    cli_dirs="compiler/testData/cli third-party/annotations third-party/java8-annotations third-party/jsr305 compiler/testData/diagnostics/tests compiler/testData/diagnostics/testsWithStdLib compiler/testData/diagnostics/helpers"
    # Kotlin's bytecode-shape corpora: instruction-count expectations over textified class files
    # (bytecodeText) and whole-class declaration listings (bytecodeListing);
    # kotlin_bytecode_text_conformance and kotlin_bytecode_listing_conformance run them.
    bytecode_dirs="compiler/testData/codegen/bytecodeText compiler/testData/codegen/bytecodeListing"
    # The matching generators and backend matcher are the selection oracle, not another
    # compiler build. Keep their original sources beside each exact-version corpus.
    selection_files=()
    selection_dirs=()
    while IFS= read -r selection_file; do
        [ -n "$selection_file" ] || continue
        selection_files+=("$selection_file")
        selection_dirs+=("${selection_file%/*}")
    done < tests/box_selection_sources.txt
    box_roots=()
    load_box_roots() {
        local roots_text
        roots_text=$(python3 scripts/box_selection.py --checkout "$root" --required-roots) || return 1
        box_roots=()
        while IFS= read -r box_root; do
            [ -n "$box_root" ] && box_roots+=("$box_root")
        done <<< "$roots_text"
        [ "${#box_roots[@]}" -gt 0 ]
    }
    mock_dir=""
    if [ -d "$root/.git" ] && [ -d "$box" ]; then
        mock_dir="$(mock_dir_at_tag)"
    fi
    complete=0
    if [ -n "$mock_dir" ] && [ -f "$root/$mock_dir/rt.jar" ]; then
        complete=1
        for dir in $cli_dirs $bytecode_dirs; do [ -d "$root/$dir" ] || complete=0; done
        for selection_file in "${selection_files[@]}"; do
            [ -f "$root/$selection_file" ] || complete=0
        done
        if [ "$complete" = 1 ]; then
            load_box_roots || exit 1
            for box_root in "${box_roots[@]}"; do
                [ -d "$root/$box_root" ] || complete=0
            done
        fi
    fi
    if [ "$complete" = 1 ]; then
        echo "$box"
        exit 0
    fi
    # CI sets this after restoring an immutable cache entry: a hit must already hold every input,
    # so fetching here would mean the cache key no longer names what the checkout contains.
    if [ "${KRUSTY_BOX_CORPUS_OFFLINE:-}" = 1 ]; then
        echo "the restored v${ver} corpus checkout is incomplete and KRUSTY_BOX_CORPUS_OFFLINE=1 forbids fetching; version its cache key" >&2
        exit 1
    fi
    if [ -n "$mock_dir" ]; then
        # A cache provisioned before the mock JDK, the CLI corpus, the diagnostics test data, the
        # bytecode corpora or the generator sources were needed: extend it rather than accept it.
        echo "adding the mock JDK, CLI corpus, diagnostics test data, bytecode corpora and generator sources to Kotlin v${ver}…" >&2
        git -C "$root" sparse-checkout add "$mock_dir" $cli_dirs $bytecode_dirs "${selection_dirs[@]}" >&2 \
            || { echo "failed to extend the v${ver} corpus checkout" >&2; exit 1; }
    else
        # No checkout, or a restored one whose tree cannot name its mock JDK: provision afresh.
        clone_corpus
    fi
    load_box_roots || exit 1
    git -C "$root" sparse-checkout add "${box_roots[@]}" >&2 \
        || { echo "failed to provision the upstream box roots for v${ver}" >&2; exit 1; }
    [ -d "$box" ] || { echo "box dir missing after sparse checkout: $box" >&2; exit 1; }
    [ -f "$root/$mock_dir/rt.jar" ] \
        || { echo "mock JDK missing after sparse checkout: $root/$mock_dir/rt.jar" >&2; exit 1; }
    [ -d "$root/compiler/testData/cli/jvm" ] \
        || { echo "CLI corpus missing after sparse checkout: $root/compiler/testData/cli/jvm" >&2; exit 1; }
    for selection_file in "${selection_files[@]}"; do
        [ -f "$root/$selection_file" ] \
            || { echo "selection source missing after sparse checkout: $root/$selection_file" >&2; exit 1; }
    done
    for box_root in "${box_roots[@]}"; do
        [ -d "$root/$box_root" ] \
            || { echo "upstream box root missing after sparse checkout: $root/$box_root" >&2; exit 1; }
    done
    echo "$box"

# The compiler plugins whose descriptor names an upstream box corpus, one per line.
plugin-corpora:
    @grep -l '^upstream' src/plugins/*/boxes/corpus.txt | sed 's|src/plugins/\([^/]*\)/boxes/corpus.txt|\1|'

# Provision a compiler plugin's upstream box corpus: the `upstream` and `support` paths its descriptor
# (src/plugins/<name>/boxes/corpus.txt) names, from JetBrains/kotlin at the matching tag —
# blobless+sparse, idempotent. These are the reference suites our own plugin conformance tests mirror
# (and must meet-or-exceed). Prints the checkout root; each `upstream` path is below it.
plugin-corpus PLUGIN VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    plugin="{{PLUGIN}}"
    ver="{{VERSION}}"
    descriptor="$(ls src/plugins/"$plugin"/boxes/corpus.txt 2>/dev/null || true)"
    [ -n "$descriptor" ] || { echo "no plugin corpus descriptor for $plugin" >&2; exit 1; }
    mapfile -t upstream < <(sed -n 's/^\(upstream\|support\)[[:space:]]*=[[:space:]]*//p' "$descriptor")
    [ "${#upstream[@]}" -gt 0 ] || { echo "plugin $plugin names no upstream corpus" >&2; exit 1; }
    root="$PWD/target/cache/plugin-corpus/$plugin/$ver"
    complete=1
    for dir in "${upstream[@]}"; do [ -e "$root/$dir" ] || complete=0; done
    if [ "$complete" = 1 ]; then echo "$root"; exit 0; fi
    echo "cloning the $plugin box corpus (v${ver})…" >&2
    rm -rf "$root"
    while read -r name; do unset "$name"; done < <(git rev-parse --local-env-vars)
    git clone --depth 1 --filter=blob:none --sparse --branch "v${ver}" \
        https://github.com/JetBrains/kotlin.git "$root" >&2 \
        || { echo "failed to clone JetBrains/kotlin v${ver}" >&2; rm -rf "$root"; exit 1; }
    # Non-cone patterns: an `upstream` entry is a directory but a `support` entry is one file.
    git -C "$root" sparse-checkout set --no-cone "${upstream[@]/#//}" >&2
    for dir in "${upstream[@]}"; do
        [ -e "$root/$dir" ] || { echo "$plugin corpus path missing after sparse checkout: $dir" >&2; exit 1; }
    done
    echo "$root"

# Provision the KSP reference test corpus (google/ksp kotlin-analysis-api/testData + its test-utils
# processors) — shallow+sparse, idempotent. The authoritative KSP capability suite our own KSP
# conformance tests mirror (and must meet-or-exceed). Point KRUSTY_KSP_TESTDATA_DIR at the printed
# path. KSP_REF defaults to the repo default branch (no version tags published as branches).
ksp-corpus KSP_REF="main":
    #!/usr/bin/env bash
    set -euo pipefail
    ref="{{KSP_REF}}"
    root="$PWD/target/cache/ksp-corpus/$ref"
    td="$root/kotlin-analysis-api/testData"
    if [ -d "$td" ]; then echo "$td"; exit 0; fi
    echo "cloning google/ksp test corpus (${ref})…" >&2
    rm -rf "$root"
    while read -r name; do unset "$name"; done < <(git rev-parse --local-env-vars)
    git clone --depth 1 --filter=blob:none --sparse --branch "$ref" \
        https://github.com/google/ksp.git "$root" >&2 \
        || { echo "failed to clone google/ksp ${ref}" >&2; rm -rf "$root"; exit 1; }
    git -C "$root" sparse-checkout set kotlin-analysis-api/testData test-utils >&2
    [ -d "$td" ] || { echo "ksp testData dir missing after sparse checkout: $td" >&2; exit 1; }
    echo "$td"

# Run the full suite against EVERY supported Kotlin reference version, in parallel — locally and in
# CI alike. Parallelization lives here, not in a CI matrix, so `just test-all` behaves identically
# everywhere and needs no GitHub-Actions infra. Each version gets its own CARGO_TARGET_DIR (so the
# concurrent cargo runs don't fight over the build lock) and its own log; KRUSTY_LANGUAGE_VERSION is
# exported for the differential harness. The actual suite still goes through `run-tests.sh`, which uses
# the disk-lean `gate` profile instead of Cargo's default debug test profile. Parallel sessions stay
# isolated by the per-version target dirs; do not recycle space by deleting a tree another run may use.
# Incremental state is disabled for these per-version CI-style targets; deps and test binaries are still
# retained and reused, but Cargo skips the largest low-value cache layer.
#
# Set KRUSTY_KOTLINC_<ver> (dots->underscores) to point a version at a specific kotlinc, else the
# vendored dist from `just kotlinc` (.kotlinc/<ver>/...) is used automatically, else the ambient
# KRUSTY_KOTLINC.
test-all *ARGS:
    #!/usr/bin/env bash
    set -uo pipefail
    mkdir -p target
    # Pre-provision sequentially (idempotent) so the parallel runs below don't race on the same
    # clone/download. Each version gets its own kotlinc dist + box corpus.
    while read -r v; do
        [ -z "$v" ] && continue
        just kotlinc "$v" >/dev/null || exit 1
        just box-corpus "$v" >/dev/null || exit 1
    done < <(just kotlin-versions)
    declare -a pids=() tags=()
    while read -r v; do
        [ -z "$v" ] && continue
        kc_var="KRUSTY_KOTLINC_${v//[.-]/_}"
        kc="${!kc_var:-}"
        vendored="$PWD/target/cache/kotlinc/$v/kotlinc/bin/kotlinc"
        [ -z "$kc" ] && [ -x "$vendored" ] && kc="$vendored"
        [ -z "$kc" ] && kc="${KRUSTY_KOTLINC:-}"
        ( CARGO_TARGET_DIR="target/kt-$v" \
          CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}" \
          KRUSTY_LANGUAGE_VERSION="$v" \
          KRUSTY_KOTLINC="$kc" \
          KRUSTY_KOTLIN_BOX_DIR="$PWD/target/cache/box-corpus/$v/compiler/testData/codegen/box" \
          ./run-tests.sh {{ARGS}} > "target/test-$v.log" 2>&1 ) &
        pids+=("$!"); tags+=("$v")
    done < <(just kotlin-versions)
    [ "${#pids[@]}" -gt 0 ] || { echo "no Kotlin versions in the manifest" >&2; exit 1; }
    rc=0
    for i in "${!pids[@]}"; do
        if wait "${pids[$i]}"; then
            echo "ok:     Kotlin ${tags[$i]}"
        else
            echo "FAILED: Kotlin ${tags[$i]}  (tail target/test-${tags[$i]}.log)" >&2
            tail -n 15 "target/test-${tags[$i]}.log" >&2
            rc=1
        fi
    done
    exit $rc

# --- Kotlin box-suite conformance (drives the README conformance and JVM byte-equality badges) ---

# Build the krusty-build library test binary and print its path. Gradle lanes run this prebuilt
# binary; they do not compile krusty again.
#
# CI builds this right after `just tool-test-bin`, and must reuse that build's krusty.
# krusty-build's own dev-dependencies add the features the root package's dev-dependencies add
# there; when they drift, krusty compiles a second time (270-400 s on a 4-core runner), so CI
# names the compiler crates in CARGO_TEST_BINARY_REUSE and this build fails instead.
krusty-build-tests:
    #!/usr/bin/env bash
    set -euo pipefail
    scripts/cargo-test-binary.sh krusty_build -p krusty-build --lib

# The normal compiler unit suite, which exact-version CI rows run without rebuilding Rust.
compiler-unit-tests:
    #!/usr/bin/env bash
    set -euo pipefail
    scripts/cargo-test-binary.sh krusty -p krusty --lib

# Hold one release's Native, Wasm/JS and Wasm/WASI stdlib KLIBs to their exact-identity
# implementation backlogs (`tests/klib_uncovered_implementations/`), using the compiler unit binary
# BIN (`just compiler-unit-tests`). Each target reads that release's own stdlib.
klib-implementation-coverage BIN VERSION=`just max-version`:
    #!/usr/bin/env bash
    set -euo pipefail
    bin="$(realpath "{{BIN}}")"
    export KRUSTY_LANGUAGE_VERSION="{{VERSION}}"
    export KRUSTY_KOTLIN_NATIVE="$(just kotlin-native "{{VERSION}}")"
    export KRUSTY_KOTLINC="$(just kotlinc "{{VERSION}}")"
    KRUSTY_REQUIRE_KLIB=1 KRUSTY_REQUIRE_KLIB_IMPLEMENTATION_TARGETS=native,wasm-js,wasm-wasi \
      "$bin" klib_libraries::tests::implementation_coverage:: --nocapture

# Build the conformance test binary and print its path.
conformance-bin:
    #!/usr/bin/env bash
    set -euo pipefail
    scripts/cargo-test-binary.sh conformance --test conformance

# CI's tool-bins job: the conformance and e2e binaries and the `krusty` CLI (target/gate/krusty)
# from one Cargo invocation, printing the TARGET test binary (`conformance` or `e2e`). The CLI alone
# resolves libc, object and once_cell without the features the root package's dev-dependencies
# add, so building them apart compiled krusty twice. The same selection again only prints the
# other target: Cargo finds nothing to rebuild.
tool-test-bin TARGET:
    #!/usr/bin/env bash
    set -euo pipefail
    scripts/cargo-test-binary.sh --build "{{TARGET}}" -p krusty-cli -p krusty --test conformance --test e2e --bin krusty

# Run the codegen/box conformance suite and print the case report "<pct> <passed> <applicable>":
# applicable cases whose box() returns "OK". The same run's JVM byte report "<pct> <matched> <total>",
# matching `.class` bytes against the same version's kotlinc over those cases, goes to stderr and,
# when BYTES names a file, to BYTES (see scripts/conformance-report.sh). The suite's exit status
# separately holds every file's box() outcome to the version's exact fail/not-applicable manifests.
conformance VERSION=`just max-version` BYTES="":
    #!/usr/bin/env bash
    set -euo pipefail
    just conformance-run "$(just conformance-bin)" "{{VERSION}}" "{{BYTES}}"

# Run a PREBUILT conformance test binary (path BIN) against Kotlin VERSION and print the case report
# "<pct> <passed> <applicable>" summed over every shard; the JVM byte report "<pct> <matched> <total>"
# summed the same way goes to stderr and to BYTES when given. The test writes both reports before its
# assertions, so callers receive the metrics even when a file disagrees with the outcome manifests.
conformance-run BIN VERSION BYTES="":
    #!/usr/bin/env bash
    set -euo pipefail
    bash scripts/conformance-run.sh "{{BIN}}" "{{VERSION}}" "{{BYTES}}"

# Run the Native codegen/box ratchet with a prebuilt conformance binary. Provisioning is explicit
# here so a fresh CI step gets the exact compiler/corpus selected by VERSION rather than depending
# on environment mutations from an earlier shell.
native-conformance-run BIN VERSION REPORT="":
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{VERSION}}"
    kotlinc="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    box_dir="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$v")}"
    # Native cases are analyzed against this version's Kotlin/Native stdlib KLIB.
    kotlin_native="${KRUSTY_KOTLIN_NATIVE:-$(just kotlin-native "$v")}"
    KRUSTY_LANGUAGE_VERSION="$v" \
      KRUSTY_KOTLINC="$kotlinc" \
      KRUSTY_KOTLIN_BOX_DIR="$box_dir" \
      KRUSTY_KOTLIN_NATIVE="$kotlin_native" \
      bash scripts/native-conformance-run.sh "{{BIN}}" {{ if REPORT != "" { quote(REPORT) } else { "" } }}

# Run one Wasm box lane (`wasm-js` or `wasm-wasi`) of a prebuilt conformance binary for one Kotlin
# version, as `native-conformance-run` does for Native. Needs Node.js 22 or newer on PATH.
wasm-conformance-run LANE BIN VERSION REPORT="":
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{VERSION}}"
    kotlinc="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    box_dir="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$v")}"
    KRUSTY_LANGUAGE_VERSION="$v" \
      KRUSTY_KOTLINC="$kotlinc" \
      KRUSTY_KOTLIN_BOX_DIR="$box_dir" \
      bash scripts/box-lane-run.sh "{{LANE}}" "{{BIN}}" {{ if REPORT != "" { quote(REPORT) } else { "" } }}

# Run every JVM-owned non-box conformance test with the binary from `conformance-bin`. CI invokes
# this beside `conformance-run` in every supported-version JVM row. Runnable-target tests have
# target-owned recipes below. A sibling `krusty` next to BIN is the CLI.
conformance-regressions BIN VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    bash scripts/conformance-regressions.sh "{{BIN}}" "{{VERSION}}"

# Run the diagnostics test data lane (kotlinc's diagnostics cases, scored by false accepts) with the
# binary from `conformance-bin`. Ordinary runs ignore it; CI runs this for the newest supported
# Kotlin. Bless with KRUSTY_BLESS_DIAGNOSTICS_EXPECTATIONS=1. A sibling `krusty` next to BIN is the CLI.
diagnostics-conformance BIN VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    bash scripts/diagnostics-conformance.sh "{{BIN}}" "{{VERSION}}"

# Run focused Native conformance tests only after provisioning the exact Native distribution whose
# stdlib KLIB owns their semantics. The corpus itself remains in `native-conformance-run`.
native-conformance-regressions BIN VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{VERSION}}"
    kotlin_native="${KRUSTY_KOTLIN_NATIVE:-$(just kotlin-native "$v")}"
    KRUSTY_KOTLIN_NATIVE="$kotlin_native" \
      bash scripts/target-conformance-regressions.sh native "{{BIN}}" "$v"

# Run focused Wasm conformance tests in the Wasm row, after its exact target KLIBs have been
# provisioned by the box lanes. The two corpus functions remain in their dedicated runners.
wasm-conformance-regressions BIN VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{VERSION}}"
    kotlinc="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    deps_cache="${KRUSTY_DEPS_CACHE:-$PWD/target/cache/krusty-deps}"
    KRUSTY_KOTLINC="$kotlinc" \
      KRUSTY_DEPS_CACHE="$deps_cache" \
      bash scripts/target-conformance-regressions.sh wasm "{{BIN}}" "$v"

# Preview the shields.io endpoint badges in docs/badges/*.json (untracked) for the max version.
# With no arguments it runs both target lanes; pass CASES, BYTES, and NATIVE together to render
# downloaded reports. The master release job publishes the same payloads; nothing here publishes.
conformance-badge CASES="" BYTES="" NATIVE="":
    #!/usr/bin/env bash
    set -euo pipefail
    v="$(just max-version)"
    cases='{{CASES}}'
    bytes='{{BYTES}}'
    native='{{NATIVE}}'
    if [ -z "$cases" ] && [ -z "$bytes" ] && [ -z "$native" ]; then
      mkdir -p target
      cases="target/conformance-$v.report"
      bytes="target/jvm-byte-equality-$v.report"
      native="target/native-conformance-$v.report"
      just conformance "$v" "$bytes" > "$cases"
      just native-conformance-run "$(just conformance-bin)" "$v" "$native"
    elif [ -z "$cases" ] || [ -z "$bytes" ] || [ -z "$native" ]; then
      echo "conformance-badge: pass CASES, BYTES, and NATIVE together, or none" >&2
      exit 2
    fi
    mkdir -p docs/badges
    trap 'rm -f docs/badges/conformance.json.tmp docs/badges/jvm-byte-equality.json.tmp docs/badges/native-conformance.json.tmp' EXIT
    bash scripts/conformance-badge.sh json conformance "$cases" "$v" > docs/badges/conformance.json.tmp
    bash scripts/conformance-badge.sh json jvm-byte-equality "$bytes" "$v" \
      > docs/badges/jvm-byte-equality.json.tmp
    bash scripts/conformance-badge.sh json native-conformance "$native" "$v" \
      > docs/badges/native-conformance.json.tmp
    mv docs/badges/conformance.json.tmp docs/badges/conformance.json
    mv docs/badges/jvm-byte-equality.json.tmp docs/badges/jvm-byte-equality.json
    mv docs/badges/native-conformance.json.tmp docs/badges/native-conformance.json
    printf '{"schemaVersion":1,"label":"Kotlin","message":"%s","color":"blue"}\n' \
      "$v" > docs/badges/kotlin.json
    echo "wrote docs/badges/conformance.json + jvm-byte-equality.json + native-conformance.json + kotlin.json"

# Run the box-corpus survey — the roadmap of why krusty SKIPS a codegen/box test (the unresolved /
# unsupported buckets, most-frequent first). Provisions the SAME version-matched, cached corpus +
# toolchain the conformance gate uses (never a random local checkout), so the buckets reflect the
# supported Kotlin version. Optional `[CATEGORY]` lists the files in a matching bucket.
survey *ARGS:
    #!/usr/bin/env bash
    set -euo pipefail
    v="$(just max-version)"
    export KRUSTY_KOTLINC="${KRUSTY_KOTLINC:-$(just kotlinc "$v")}"
    box="${KRUSTY_KOTLIN_BOX_DIR:-$(just box-corpus "$v")}"
    cargo build --release -p krusty-jvm --bin survey >&2
    if [ -n "{{ARGS}}" ]; then
        ./target/release/survey "$box" --samples {{ARGS}}
    else
        ./target/release/survey "$box"
    fi

# Install git hooks via lefthook (reads lefthook.yml). Needs lefthook on PATH.
install-hooks: install-merge-drivers
    @command -v lefthook >/dev/null 2>&1 || { echo "lefthook not found — install it: https://lefthook.dev (e.g. 'go install github.com/evilmartians/lefthook@latest' or your package manager)" >&2; exit 1; }
    lefthook install
    @echo "git hooks installed via lefthook"

# --- versioning: krusty's release version = supported Kotlin reference version + build number ---
#
# The kotlin-versions manifest lists the Kotlin reference versions (major.minor.patch, or the same
# with -BetaN, -RC, or -RCN) krusty is validated against. The MAX is krusty's headline release
# version: the newest stable entry. A pre-release precedes the stable release of the same numbers
# and stays supported, but it is not the headline. Every entry is also tested in parallel by CI
# against that kotlinc. The build number resets per reference version (commits since its baseline),
# so 2.4.20-build.3 is the 3rd krusty build supporting Kotlin 2.4.20.

# Supported Kotlin reference versions, oldest first.
kotlin-versions:
    @grep -vE '^\s*(#|$)' {{manifest}} | awk '{print $1}' | bash scripts/sort-kotlin-versions.sh

# Comma-separated list of supported Kotlin reference versions (advertised by `krusty -version`).
supported-kotlin:
    @grep -vE '^\s*(#|$)' {{manifest}} | awk '{print $1}' | bash scripts/sort-kotlin-versions.sh | paste -sd, -

# Newest stable Kotlin reference version — krusty's release version (without the build suffix).
# A pre-release can sort last and still not be this version.
max-version:
    @scripts/max-kotlin-version.sh {{manifest}}

# JSON array of supported Kotlin reference versions, for the GitHub Actions test matrix.
matrix-json:
    @grep -vE '^\s*(#|$)' {{manifest}} | awk '{print $1}' | bash scripts/sort-kotlin-versions.sh | awk 'BEGIN{printf "["} {printf "%s\"%s\"",(NR>1?",":""),$0} END{print "]"}'

# Build number for a Kotlin reference version: commits since its baseline + 1 (resets per version,
# reproducible from any clone, no CI state).
build-number VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    base=$(awk -v k="{{VERSION}}" '$1==k && $1!~/^#/ {print $2; f=1} END{if(!f) print "__missing__"}' {{manifest}})
    if [ "$base" = "__missing__" ]; then
        echo "unknown Kotlin reference version: {{VERSION}} (not in {{manifest}})" >&2
        exit 1
    fi
    if [ "$base" = "-" ] || [ -z "$base" ]; then
        git rev-list --count HEAD
    else
        if ! git merge-base --is-ancestor "$base" HEAD; then
            echo "Kotlin {{VERSION}} baseline $base is not an ancestor of HEAD" >&2
            exit 1
        fi
        count=$(git rev-list --count "${base}..HEAD")
        echo $((count + 1))
    fi

# Full krusty release version: <max-reference-version>-build.<n>  (e.g. 2.4.20-build.3).
# SemVer prerelease, so builds are strictly ordered (2.4.20-build.3 > 2.4.20-build.2).
version:
    #!/usr/bin/env bash
    set -euo pipefail
    v=$(just max-version)
    number=$(just build-number "$v")
    echo "${v}-build.$number"

# Build optimized compiler and LSP executables from their independent workspace packages.
build-release TARGET="":
    #!/usr/bin/env bash
    set -euo pipefail
    export KRUSTY_VERSION="$(just version)"
    export KRUSTY_KOTLIN_SUPPORT="$(just supported-kotlin)"
    if [ -n "{{TARGET}}" ]; then
        cargo build --locked --release --timings --target {{TARGET}} -p krusty-cli -p krusty-lsp --bin krusty --bin krusty-lsp
    else
        cargo build --locked --release --timings -p krusty-cli -p krusty-lsp --bin krusty --bin krusty-lsp
    fi
    echo "built krusty and krusty-lsp $KRUSTY_VERSION (supported Kotlin: $KRUSTY_KOTLIN_SUPPORT) ${TARGET:+for {{TARGET}}}"

# Package one executable into dist/ (.tar.gz on unix, .zip on windows). PRODUCT defaults to the
# compiler for compatibility; release CI invokes this once for `krusty` and once for `krusty-lsp`.
package TARGET PRODUCT="krusty":
    #!/usr/bin/env bash
    set -euo pipefail
    ver=$(just version)
    product="{{PRODUCT}}"
    case "$product" in
        krusty|krusty-lsp) ;;
        *) echo "unknown release product: $product" >&2; exit 2 ;;
    esac
    bindir="target/{{TARGET}}/release"
    name="${product}-${ver}-{{TARGET}}"
    mkdir -p dist
    # The compiler reads its platform libraries from `platform-libraries/` beside the executable,
    # so a user's build needs no Kotlin/Native distribution. They are made here from sources, for
    # every supported release; they do not depend on the host the archive is for.
    staging="$(mktemp -d)"
    trap 'rm -rf "$staging"' EXIT
    if [[ "{{TARGET}}" == *windows* ]]; then binary="${product}.exe"; else binary="$product"; fi
    cp "$bindir/$binary" "$staging/"
    # The Apache license and the notices of the code krusty carries travel with the binary.
    cp LICENSE THIRD_PARTY_NOTICES.md "$staging/"
    # So do the license notices of the crates linked into this binary for this target. The script
    # refuses a crate that offers no permissive license.
    if [ "$product" = krusty ]; then cargo_package=krusty-cli; else cargo_package="$product"; fi
    python3 scripts/dependency-notices.py "$cargo_package" "{{TARGET}}" > "$staging/THIRD_PARTY_DEPENDENCY_NOTICES.md"
    if [ "$product" = krusty ]; then
        mkdir -p "$staging/platform-libraries"
        for release in $(just supported-kotlin | tr , ' '); do
            # Release CI makes them once and hands every host the same directory; elsewhere they
            # are made here.
            made="$PWD/target/cache/platform-libraries/$release"
            [ -d "$made/linux_x64" ] || just platform-libraries "$release" >/dev/null
            mkdir -p "$staging/platform-libraries/$release"
            cp -R "$made/." "$staging/platform-libraries/$release/"
            rm -f "$staging/platform-libraries/$release/.made"
        done
    fi
    if [[ "{{TARGET}}" == *windows* ]]; then
        out="$PWD/dist/${name}.zip"
        rm -f "$out"
        if command -v 7z >/dev/null 2>&1; then
            ( cd "$staging" && 7z a -tzip "$out" * >/dev/null )
        else
            ( cd "$staging" && zip -qr "$out" * )
        fi
        echo "dist/${name}.zip"
    else
        tar -C "$staging" -czf "dist/${name}.tar.gz" "$binary" LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY_DEPENDENCY_NOTICES.md $([ "$product" = krusty ] && echo platform-libraries)
        echo "dist/${name}.tar.gz"
    fi

# Package the Zed extension source into dist/.
package-zed:
    #!/usr/bin/env bash
    set -euo pipefail
    ver=$(just version)
    src="editors/zed"
    staging_root="$(mktemp -d)"
    trap 'rm -rf "$staging_root"' EXIT
    staging="$staging_root/krusty-zed"
    mkdir -p "$staging"
    cp -R "$src/." "$staging/"
    rm -rf "$staging/target"
    cp LICENSE THIRD_PARTY_NOTICES.md "$staging/"
    sed -i.bak -E "s/^version = \".*\"/version = \"$(just max-version)\"/" "$staging/extension.toml"
    rm -f "$staging/extension.toml.bak"
    mkdir -p dist
    tar -C "$(dirname "$staging")" -czf "dist/krusty-zed-${ver}.tar.gz" "krusty-zed"
    echo "dist/krusty-zed-${ver}.tar.gz"
