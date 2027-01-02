//! A class a lambda of an inline call declares inside a reified function is code of that function:
//! constructing it is marked for reification, as kotlinc marks it.

use super::common;

const SOURCE: &str = r#"
package lib

fun later(block: () -> Unit) {
    block()
}

inline fun once(block: () -> Unit) {
    block()
}

inline fun <reified T> direct(value: Any, hits: StringBuilder) {
    later { if (value is T) hits.append('d') }
}

inline fun <reified T> nested(value: Any, hits: StringBuilder) {
    once { later { if (value is T) hits.append('n') } }
}
"#;

#[test]
fn a_class_declared_in_an_inline_lambda_is_marked_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Lib.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
