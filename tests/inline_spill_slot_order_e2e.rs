//! Operands the caller pushed before an inlined body opens are saved by kotlinc's FixStack above
//! every local the body uses. The saved operands and the result they wait under keep the slots
//! FixStack gave them, in that order, instead of being renumbered with the body's locals.

use super::common;

#[test]
fn saved_operands_keep_their_slots_beside_the_inline_result_like_kotlinc() {
    const SRC: &str = r#"class Holder {
    val a: Int = run {
        val p = "x".let { it.trim() }
        7
    }
    val b: String = run {
        val q = "y".let { it.trim() }
        q
    }
    var c: Int = 0
    fun assign() {
        c = run {
            val p = "z".let { it.trim() }
            p.length
        }
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("InlineSpillSlotOrder.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
