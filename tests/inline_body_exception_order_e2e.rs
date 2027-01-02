//! kotlinc's inliner sorts the exception entries of an inline body's own `try` blocks. The
//! entries of the method around the expansion keep the order their code was written in: a
//! `finally` that expands `runCatching` registers that catch ahead of the enclosing catch-all.

use super::common;

#[test]
fn an_expanded_inline_call_leaves_the_enclosing_exception_order_alone() {
    const SRC: &str = r#"class Rows {
    fun note() {}

    fun finishes(text: String): String {
        val trimmed = text.trim()
        try {
            return trimmed.let { it + "x" }
        } finally {
            runCatching { note() }.onFailure { println(it.message) }
        }
    }

    fun recovers(text: String): String {
        try {
            note()
        } finally {
            runCatching { note() }
        }
        return text.let { it + "x" }
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("InlineBodyExceptionOrder.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
