//! kotlinc opens the row of an unchecked cast at the boxing of a primitive operand once an inlined
//! operand has left the line forgotten, so the row sits before `Integer.valueOf`, not at the
//! `checkcast` that follows it.

use super::common;

#[test]
fn a_cast_of_an_inlined_primitive_result_marks_its_line_at_the_boxing() {
    const SRC: &str = r#"@Suppress("UNCHECKED_CAST")
class CastBoxLine<T : Any>(private val type: Class<T>) {
    fun read(s: String): T {
        return when (type) {
            Int::class.java, Integer::class.java -> s.toInt() as T
            Long::class.java -> s.toLong() as T
            else -> error("unsupported")
        }
    }

    fun other(s: String): T {
        val v = s.toInt() as T
        return v
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("CastBoxLine.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
