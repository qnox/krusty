//! Exiting `while (e != null && e !is Header)` leaves the variable as `Header?`.
//! kotlinc 2.4.21 accepts that program and reports no diagnostics.
//!
//! `while (x !is String) { break }` does not make `x` a `String` on the JVM, on Kotlin/Native, or
//! on Kotlin/Wasm: each reference compiler reports the unresolved `length` reads. Native's defect
//! is only the unchecked `as?` cast, pinned by `tests/kotlinc_defects_e2e.rs`.

use krusty::compilation_target::CompilationTarget;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::kotlin_version::{Quirk, ReferenceProfile};

use super::common::{self, CompilerOutcome};

#[test]
fn a_while_negated_type_check_smart_casts_the_value_that_exits() {
    let source = include_str!("box_regressions/whileNegatedTypeCheckSmartCast.kt");
    let result = common::compiler_diagnostics(
        &[("whileNegatedTypeCheckSmartCast.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "whileNegatedTypeCheckSmartCast",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}

/// `while (x !is String) { break }` does not make `x` a `String`. kotlinc 2.4.21 reports the
/// unresolved `length` reads and nothing else. A `continue`, a nested `break`, and a `do`/`while`
/// condition `break` still leave the outer value as `String`.
#[test]
fn a_break_does_not_smart_cast_the_value_that_exits_a_while() {
    let source = include_str!("box_regressions/whileBreakSkipsNegatedTypeCheck.kt");
    let rejected = "\
fun lengthAfterBreak(x: Any): Int {\n\
    while (x !is String) { break }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterLabeledBreak(x: Any): Int {\n\
    outer@ while (x !is String) {\n\
        while (true) { break@outer }\n\
    }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterNestedCondition(x: Any): Int {\n\
    while (x !is String) {\n\
        while (break) {}\n\
    }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterContinue(x: Any): Int {\n\
    while (x !is String) { continue }\n\
    return x.length\n\
}\n\
";
    let result = common::compiler_diagnostics(
        &[("whileBreakRejectsNegatedTypeCheck.kt", rejected)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 3);
    assert_eq!(kotlinc_errors.len(), 3);
    assert_break_length_stays_unresolved(
        CompilationTarget::Native,
        KlibStdlibSemantics::Native,
        rejected,
    );
    assert_break_length_stays_unresolved(
        CompilationTarget::WasmJs,
        KlibStdlibSemantics::Wasm,
        rejected,
    );
    assert_break_length_stays_unresolved(
        CompilationTarget::WasmWasi,
        KlibStdlibSemantics::Wasm,
        rejected,
    );
    common::expect_box_ok_with_stdlib(source, "whileBreakSkipsNegatedTypeCheck");
    // kotlinc-native before 2.5 answers `"kept"` for the reassignment, the join, the nested
    // function, and the closure write, then `"1"` for `afterBreak(1)`, so `box()` is
    // `"break-other"` ([`Quirk::WhileBreakPublishesFalseEdge`]). From 2.5 it checks the cast too.
    if let Some(answer) = common::kotlin_native_box(source) {
        let publishes_false_edge =
            ReferenceProfile::of_release(krusty::kotlin_version::environment_release())
                .has(Quirk::WhileBreakPublishesFalseEdge);
        assert_eq!(
            answer,
            if publishes_false_edge {
                "break-other"
            } else {
                "OK"
            }
        );
    }
}

/// `x.length` after `while (x !is String) break` is unresolved on `target`, matching that
/// target's reference compiler. Native's stdlib would otherwise publish the false edge.
fn assert_break_length_stays_unresolved(
    target: CompilationTarget,
    semantics: KlibStdlibSemantics,
    source: &str,
) {
    let file = "whileBreakRejectsNegatedTypeCheck.kt";
    let Some(stdlib) = krusty::toolchain::kotlin_stdlib_klib(target) else {
        assert!(
            std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none()
                && std::env::var_os("KRUSTY_REQUIRE_KOTLIN_NATIVE").is_none()
                && std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "{target:?} stdlib is required"
        );
        return;
    };
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
        .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"));
    let diagnostics = common::front_end_diagnostic_records_with_provider(
        source,
        common::with_native_plugins(target, Box::new(libraries.for_compilation())),
        &krusty::features::LangFeatures::from_environment(),
    );
    let errors = common::diagnostic_locations(source, &diagnostics)
        .into_iter()
        .map(|located| {
            let (position, message) = located
                .split_once(": error: ")
                .unwrap_or_else(|| panic!("unexpected located diagnostic: {located}"));
            format!("{file}:{position}: {message}")
        })
        .collect::<Vec<_>>();
    let actual = CompilerOutcome {
        accepted: errors.is_empty(),
        errors,
    };
    assert!(
        !actual.accepted,
        "{target:?} resolved `x.length` after a while-break"
    );
    assert_eq!(actual.errors.len(), 3, "{target:?} {actual:?}");
    if let Some(reference) = common::reference_outcome(target, &[(file, source)], &[]) {
        assert_eq!(actual, reference, "{target:?}");
    }
}
