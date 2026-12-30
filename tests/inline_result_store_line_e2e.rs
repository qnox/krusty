//! kotlinc marks the line of an inlined call again once its body ends, and a declaration stores the
//! result under that line first: for a receiver chain that starts on an earlier line, the line of
//! the `let` call, not the line the chain starts on.

use super::common;

#[test]
fn a_declaration_stores_an_inlined_result_on_the_call_line() {
    const SRC: &str = r#"class Chains {
    fun fromTransform(text: String): String {
        val result =
            text
                .trim()
                .let { it + "x" }
        return result
    }

    fun fromFallback(text: String): String {
        val result =
            text
                .trim()
                .let { lookup(it) ?: "none" }
        return result
    }

    private fun lookup(key: String): String? = key.ifEmpty { null }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("InlineResultStoreLine.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
