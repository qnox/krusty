//! An inlined call whose function argument is a plain function value, not a lambda, keeps the line
//! entry kotlinc writes after the store of the inline receiver.

use super::common;

#[test]
fn a_function_value_argument_of_an_inlined_call_has_the_reference_line_table() {
    let classes = common::classes_against_kotlinc_module(&[(
        "FunctionValue.kt",
        r#"
fun <T> collect(emit: MutableList<T>.() -> Unit): List<T> = mutableListOf<T>().apply(emit)
"#,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
