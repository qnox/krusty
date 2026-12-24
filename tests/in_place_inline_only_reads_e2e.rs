//! Straight-line reads, loads, and array allocations (`RefGet`, `LateinitCheck`, `EnumEntry`,
//! `SingletonValue`, `StaticInstance`, `ClassConst`, `NewArray`) write no locals and leave
//! arguments on the operand stack in place when passed to `@InlineOnly` calls, matching kotlinc.

use super::common;

const SOURCE: &str = r#"
enum class E { A }
object Obj { override fun toString() = "Obj" }
class HasComp { companion object { override fun toString() = "Comp" } }

fun testRefGetPrimitive(sb: StringBuilder) {
    var x = 0
    val inc = { x = 42 }
    inc()
    sb.appendLine(x)
}

fun testRefGetObject(sb: StringBuilder) {
    var s = "a"
    val set = { s = "b" }
    set()
    sb.appendLine(s)
}

fun testLateinitDefinite(sb: StringBuilder) {
    lateinit var s: String
    s = "hi"
    sb.appendLine(s)
}

fun testLateinitConditional(sb: StringBuilder, b: Boolean) {
    lateinit var s: String
    if (b) s = "hi"
    sb.appendLine(s)
}

fun testEnumSingletonAndClass(sb: StringBuilder) {
    sb.appendLine(E.A)
    sb.appendLine(Obj)
    sb.appendLine(HasComp)
    sb.appendLine(String::class.java)
}

fun testNewArray(sb: StringBuilder, n: Int) {
    sb.appendLine(IntArray(n).size)
}

fun box(): String {
    val sb = StringBuilder()
    testRefGetPrimitive(sb)
    testRefGetObject(sb)
    testLateinitDefinite(sb)
    testLateinitConditional(sb, true)
    testEnumSingletonAndClass(sb)
    testNewArray(sb, 3)
    val expected = "42\nb\nhi\nhi\nA\nObj\nComp\nclass java.lang.String\n3\n"
    return if (sb.toString() == expected) "OK" else "FAIL: ${sb}"
}
"#;

#[test]
fn in_place_inline_only_reads_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("InPlaceInlineOnlyReads.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn in_place_inline_only_reads_keep_behavior() {
    common::expect_box_same_as_kotlinc(SOURCE, "InPlaceInlineOnlyReads");
}
