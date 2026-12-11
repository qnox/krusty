//! Unqualified `this` in a constructor header names the enclosing instance when one exists.
//!
//! The instance under construction is not initialized. An anonymous object written in a class,
//! and an inner class, still have an enclosing instance, and kotlinc passes that instance. A
//! header with no enclosing instance keeps the uninitialized-`this` diagnostic.

use super::common;

fn assert_diagnostics(source: &str, errors: &[&str]) {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Main.kt", source)],
        &[common::stdlib_jar()],
        &[],
    );
    let render = |diagnostics: &[common::CompilerError]| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let krusty_warnings = render(&common::compiler_warnings(&krusty_output));
    let kotlinc_warnings = render(&common::compiler_warnings(&result.reference_stderr));
    assert_eq!(kotlinc_errors, errors, "kotlinc diagnostic list");
    assert_eq!(
        kotlinc_errors.len(),
        errors.len(),
        "kotlinc diagnostic count"
    );
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "diagnostic list\n{krusty_output}"
    );
    assert_eq!(
        krusty_errors.len(),
        kotlinc_errors.len(),
        "diagnostic count"
    );
    assert_eq!(kotlinc_warnings, Vec::<String>::new(), "kotlinc warnings");
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    let code = i32::from(!errors.is_empty());
    assert_eq!(
        result.reference_code, code,
        "kotlinc exit: {}",
        result.reference_stderr
    );
    assert_eq!(result.krusty_code, code, "krusty exit: {krusty_output}");
}

#[test]
fn anonymous_object_super_call_uses_the_enclosing_instance() {
    assert_diagnostics(
        "open class Super(val host: Host)\n\
         class Host {\n\
         \x20   fun create(): Super = object : Super(this) {}\n\
         }\n",
        &[],
    );
}

#[test]
fn anonymous_object_initializer_uses_the_enclosing_instance() {
    assert_diagnostics(
        "open class Super(val host: Host)\n\
         class Host {\n\
         \x20   val created: Super = object : Super(this) {}\n\
         }\n",
        &[],
    );
}

#[test]
fn inner_generic_self_type_constructor_uses_the_outer_instance() {
    assert_diagnostics(
        "abstract class A<X, Y : A<X, Y>>\n\
         abstract class B<X, T, Y : B<X, T, Y>>(delegate: A<X, *>) : A<X, Y>() {\n\
         \x20   inner class C<R> : B<X, R, C<R>>(this)\n\
         }\n",
        &[],
    );
}

#[test]
fn inner_class_header_uses_the_outer_instance() {
    assert_diagnostics(
        "open class Super(val host: Outer)\n\
         class Outer {\n\
         \x20   inner class Inner : Super(this)\n\
         }\n",
        &[],
    );
}

#[test]
fn named_class_header_rejects_its_own_uninitialized_this() {
    assert_diagnostics(
        "open class Super(val host: Any)\n\
         class Child : Super(this)\n",
        &["Main.kt:2:21: cannot access '<this>' before the instance has been initialized."],
    );
}

#[test]
fn top_level_anonymous_object_rejects_its_own_uninitialized_this() {
    assert_diagnostics(
        "open class Super(val host: Any)\n\
         fun create() = object : Super(this) {}\n",
        &["Main.kt:2:31: cannot access '<this>' before the instance has been initialized."],
    );
}

#[test]
fn anonymous_object_super_call_passes_the_enclosing_instance() {
    let source = include_str!("box_regressions/anonymousObjectEnclosingThis.kt");
    common::expect_box_ok_with_stdlib(source, "anonymousObjectEnclosingThis");
}
