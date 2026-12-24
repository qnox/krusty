//! A context extension property's accessor lists its context parameters, then its extension
//! receiver. Reading the receiver type as the context (`No context argument for 'classId' found.`)
//! rejects a call kotlinc 2.4.21 accepts, including one whose declaration was compiled by kotlinc.

use super::common;

const OWNED: &str = include_str!("box_regressions/ContextExtensionPropertyClassId.kt");

const LIB: &str = "// LANGUAGE: +ContextParameters\n\
    package lib\n\
    interface Session\n\
    interface Ty\n\
    context(session: Session)\n\
    val Ty.classId: String\n\
    \x20 get() = \"id\"\n";

const MAIN: &str = "// LANGUAGE: +ContextParameters\n\
    package use\n\
    import lib.Session\n\
    import lib.Ty\n\
    import lib.classId\n\
    interface Symbol { val returnType: Ty }\n\
    context(_: Session)\n\
    fun Symbol.check(receiverType: Ty?): String {\n\
    \x20 val direct = returnType.classId\n\
    \x20 val safe = receiverType?.classId\n\
    \x20 return direct + (safe ?: \"\")\n\
    }\n\
    class Plain(override val returnType: Ty) : Symbol\n\
    class Value : Ty\n\
    class Scope : Session\n\
    fun box(): String {\n\
    \x20 val value = Value()\n\
    \x20 val missing = with(Scope()) { Plain(value).check(null) }\n\
    \x20 val present = with(Scope()) { Plain(value).check(value) }\n\
    \x20 return if (missing == \"id\" && present == \"idid\") \"OK\" else \"fail:$missing:$present\"\n\
    }\n";

fn assert_same_diagnostics(label: &str, result: &common::CompilerDiagnosticResult) {
    assert_eq!(
        result.reference_code, 0,
        "{label}: kotlinc rejected the program\n{}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "{label}: krusty rejected the program\n{}{}",
        result.krusty_stderr, result.krusty_stdout
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    let mut krusty = common::compiler_errors(&result.krusty_stderr);
    krusty.extend(common::compiler_errors(&result.krusty_stdout));
    assert_eq!(krusty.len(), reference.len(), "{label}: diagnostic count");
    assert_eq!(krusty, reference, "{label}");
    assert_eq!(reference.len(), 0, "{label}: diagnostic count");
}

#[test]
fn a_context_extension_property_read_matches_kotlinc() {
    let result = common::compiler_diagnostics_with_reference_args(
        &[("ContextExtensionPropertyClassId.kt", OWNED)],
        &[common::stdlib_jar()],
        &common::language_directives::kotlinc_args(OWNED),
    );
    assert_same_diagnostics("same file", &result);
    common::expect_box_ok_files_with_stdlib(
        &[("ContextExtensionPropertyClassId.kt", OWNED)],
        "ContextExtensionPropertyClassId",
    );
}

#[test]
fn a_context_extension_property_from_kotlinc_matches_kotlinc() {
    let lib = common::kotlinc_library(LIB).expect("kotlinc 2.4.21");
    let classpath = [lib, common::stdlib_jar()];
    let result = common::compiler_diagnostics_with_reference_args(
        &[("Use.kt", MAIN)],
        &classpath,
        &common::language_directives::kotlinc_args(MAIN),
    );
    assert_same_diagnostics("kotlinc dependency", &result);
    assert_eq!(
        common::expect_box_run_against_kotlinc(LIB, MAIN),
        Some("OK".to_string())
    );
    common::expect_box_ok_against("context extension property", LIB, MAIN);
}
