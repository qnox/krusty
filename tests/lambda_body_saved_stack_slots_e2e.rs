//! kotlinc runs FixStack over an inline lambda's node at that node's final `maxLocals`, so a
//! stack saved inside the lambda body sits above every local the body holds, including the
//! locals of an inline call that finished earlier in the same body.

use super::common;

#[test]
fn a_stack_saved_in_a_lambda_body_sits_above_the_locals_of_an_earlier_inline_call() {
    const SRC: &str = r#"class Fn {
    val l = mutableListOf<String>()
    fun add(s: String) {
        l.add(s)
    }
}

class PB {
    fun addAll(b: Fn, ps: List<String>, ts: List<Int>) {
        ps.forEach { param ->
            ts.forEach { println(it) }
            b.add(StringBuilder(param).apply { append("x") }.toString())
        }
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("LambdaBodySavedStack.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_stack_saved_after_a_destructuring_and_a_nested_inline_call_keeps_kotlincs_slots() {
    const SRC: &str = r#"class Spec(val n: String) {
    class Builder(val n: String) {
        var d: String? = null
        fun build() = Spec(n + d)
    }

    companion object {
        fun builder(n: String, t: Int) = Builder(n)
    }
}

class Fn {
    val l = mutableListOf<Spec>()
    fun add(s: Spec) {
        l.add(s)
    }
}

class Param(val name: String, val type: Int, val required: Boolean)

class PB {
    fun addAll(b: Fn, ps: List<Param>) {
        ps.forEach { param ->
            val (t, ts) = Pair(param.type, listOf(1))
            ts.forEach { println(it) }
            b.add(
                Spec.builder(param.name, t).apply {
                    if (!param.required) {
                        d = "null"
                    }
                }.build(),
            )
        }
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("LambdaBodySavedStack2.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
