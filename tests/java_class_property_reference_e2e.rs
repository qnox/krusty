//! `x::javaClass` selects the stdlib `javaClass` extension property: a reference to a property of
//! the receiver, not the receiver's Java class. kotlinc 2.5 warns about it, and reports an error
//! once `ForbidJavaClassPropertyReferences` is on (`-progressive`); earlier releases accept it
//! silently. Master supports only 2.4, so this pins the silent behavior and the checker is inert. A member property of the same name is another declaration and is left alone.

use super::common;

const SOURCE: &str = "class Holder { val javaClass: String = \"\" }

fun test(x: Any, h: Holder) {
    val a = x::javaClass
    val b = Any()::javaClass
    val c = 2::javaClass
    val d = x::javaClass.get()
    val e = Any::javaClass
    val member = h::javaClass

    val direct = x.javaClass
    val literal = Any::class.java
}
";

/// Krusty's and kotlinc's complete `(line, column, message)` reports of one severity.
fn reports(args: &[&str]) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics_with_shared_args(&[("Refs.kt", SOURCE)], &[], &args);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |diagnostics: Vec<common::CompilerError>| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}: {}",
                    diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    (
        render(common::compiler_errors(&krusty_output)),
        render(common::compiler_errors(&result.reference_stderr)),
        render(common::compiler_warnings(&krusty_output)),
        render(common::compiler_warnings(&result.reference_stderr)),
    )
}

/// Until `ForbidJavaClassPropertyReferences` exists in a supported release the reference is
/// accepted silently, as kotlinc 2.4 does.
#[test]
fn a_javaclass_property_reference_is_accepted_silently() {
    let (krusty_errors, kotlinc_errors, krusty_warnings, kotlinc_warnings) =
        reports(&["-no-reflect"]);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_errors, Vec::<String>::new());
    assert_eq!(kotlinc_warnings, Vec::<String>::new());
}

/// A release that does not know the feature leaves the reference alone even when it is enabled
/// by name.
#[test]
fn enabling_the_unknown_feature_leaves_the_reference_alone() {
    let (krusty_errors, kotlinc_errors, krusty_warnings, kotlinc_warnings) = reports(&[
        "-no-reflect",
        "-XXLanguage:+ForbidJavaClassPropertyReferences",
    ]);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
}
