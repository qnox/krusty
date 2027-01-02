//! kotlinc saves the operand stacks inside an inlined body when it expands the body, and the
//! caller's own FixStack runs afterwards, so the stack the caller saves around an inline call sits
//! above every slot the later bodies took.

use super::common;

#[test]
fn a_stack_saved_by_the_caller_sits_above_the_stacks_saved_inside_later_bodies() {
    const SRC: &str = r#"class P(val name: String, val type: String, val description: String)

class E(val description: String, val method: String, val path: String, val params: List<P>)

class K {
    fun b(e: E): String {
        val sb = StringBuilder()
        sb.append(e.description.ifEmpty { "${e.method} ${e.path}" })
        sb.append("x")
        if (e.params.isNotEmpty()) {
            e.params.forEach { p -> sb.append("- ${p.name}: ${p.description.ifEmpty { p.type }}\n") }
        }
        return sb.toString()
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("CallerSavedStackSlots.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
