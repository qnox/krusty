//! A `Nothing` receiver is a subtype of every receiver type, so an extension of any receiver type
//! applies to it. kotlinc 2.4.21 accepts the program and reports no diagnostics; a member the
//! `Nothing` class does not have stays unresolved.

use super::common;

const SOURCE: &str = "\
fun String.shout(): Int = length

fun <T> T.identity(): T = this

fun fromParameter(x: Nothing): Int = x.shout()

fun fromThrow(): Int = (throw Exception()).shout()

fun fromStdlib(x: Nothing): String = x.trim()

fun fromGeneric(x: Nothing): Nothing = x.identity()
";

#[test]
fn an_extension_of_any_receiver_type_applies_to_a_nothing_receiver() {
    let result = common::compiler_diagnostics(
        &[("NothingReceiverExtension.kt", SOURCE)],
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
}
