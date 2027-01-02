//! When a checked non-null cast boxes a primitive inlined operand, kotlinc re-marks the
//! operand's own line at the boxing call while keeping the cast's row at the following
//! `checkcast`.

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

fun o(s: String): Comparable<*> = s
    .length
    as Comparable<*>

fun n(s: String): Number = s
    .toInt() as Number

fun n3(s: String): Number = s
    .toInt()
    as Number

fun nullable(s: String): Number? = s
    .toInt()
    as Number?

fun counted(a: IntArray): Number = a
    .count { it > 0 }
    as Number

inline fun <T> wrap(block: () -> T): T = block()

fun inlinedOuter(s: String): Number = wrap {
    s
        .toInt()
        as Number
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("CastBoxLine.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
