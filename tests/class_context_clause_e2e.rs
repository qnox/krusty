//! A `context(…)` clause on a class is rejected by kotlinc once context parameters are enabled, with
//! the classifier then checking as if the clause were never written.

use super::common;

#[test]
fn class_context_declarations_diagnose_like_kotlinc() {
    let source = r#"
// LANGUAGE: +ContextReceivers
class Scope(val text: String)
class Owner {
    context(Scope)
    inner class Inner(val tail: String) {
        fun read(): String = text + tail
    }
}
fun box(): String = with(Scope("O")) { Owner().Inner("K") }.read()
"#;
    common::assert_errors_match_kotlinc(
        &[("Main.kt", source)],
        &common::language_directives::kotlinc_args(source),
    );
}

#[test]
fn named_class_context_parameters_diagnose_like_kotlinc() {
    let source = r#"
// LANGUAGE: +ContextParameters
context(label: String)
class Holder { fun result(): String = label }
fun box(): String = with("OK") { Holder() }.result()
"#;
    common::assert_errors_match_kotlinc(
        &[("Main.kt", source)],
        &common::language_directives::kotlinc_args(source),
    );
}
