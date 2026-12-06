//! `x::javaClass` selects the stdlib `javaClass` extension property: a reference to a property of
//! the receiver, not the receiver's Java class. kotlinc 2.5 warns about it, and reports an error
//! once `ForbidJavaClassPropertyReferences` is on (`-progressive`); earlier releases accept it
//! silently. A member property of the same name is another declaration and is left alone.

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

fn diagnosed_reference_count() -> usize {
    let release = krusty::kotlin_version::environment_release();
    let features = krusty::features::FeatureTable::for_version(release).unwrap();
    if features.get("ForbidJavaClassPropertyReferences").is_some() {
        5
    } else {
        0
    }
}

/// Kotlin 2.5 warns on all five references to the stdlib extension.
#[test]
fn java_class_property_references_match_the_selected_releases_warnings() {
    let (krusty_errors, kotlinc_errors, krusty_warnings, kotlinc_warnings) =
        reports(&["-no-reflect"]);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_errors, Vec::<String>::new());
    assert_eq!(kotlinc_warnings.len(), diagnosed_reference_count());
}

/// A release that recognizes the feature turns the warnings into errors when it is enabled.
#[test]
fn enabling_the_java_class_reference_feature_matches_the_selected_release() {
    let (krusty_errors, kotlinc_errors, krusty_warnings, kotlinc_warnings) = reports(&[
        "-no-reflect",
        "-XXLanguage:+ForbidJavaClassPropertyReferences",
    ]);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_errors.len(), diagnosed_reference_count());
    assert!(kotlinc_warnings.is_empty());
}
