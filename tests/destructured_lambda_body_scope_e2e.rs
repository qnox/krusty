//! kotlinc keeps the written body of a lambda with destructured parameters as a block of its own
//! after the component declarations, so the body's locals leave the local variable table where the
//! body's value is complete, ahead of the lambda's return, while the components stay to the end.

use super::common;

#[test]
fn destructured_lambda_body_locals_end_before_the_return_like_kotlinc() {
    const SRC: &str = r#"data class P(val a: Int, val b: String)

fun plain(m: Map<String, Any>): String = m.entries.joinToString(" ") { (k, v) ->
    val raw = v.toString()
    if (raw.contains('\n')) "$k=\"$raw\"" else "$k=$raw"
}

fun coerced(m: Map<String, List<String>>): String = m.entries.joinToString(" ") { (vault, perms) ->
    val joined = perms.joinToString(",") { "\"$it\"" }
    "{\"vault\":\"$vault\",\"permissions\":[$joined]}"
}

fun inlineSum(m: Map<String, Int>): Int {
    var total = 0
    m.forEach { (k, v) -> val s = k + v; total += s.length }
    return total
}

fun inlineMap(m: Map<String, Int>): List<String> = m.map { (k, v) -> val s = k + v; s.trim() }

fun unitBody(l: List<P>) {
    l.forEach { (a, b) -> val s = "$a$b"; println(s) }
}

fun nestedDestructure(m: Map<String, Pair<Int, Int>>): List<Int> =
    m.map { (k, p) -> val (x, y) = p; val z = x + y + k.length; z }

fun earlyReturn(m: Map<String, Int>): List<String> =
    m.mapNotNull { (k, v) -> val s = k + v; if (v > 1) return@mapNotNull null; s }

val capturing: (Pair<Int, Int>) -> () -> Int = { (a, b) -> val c = a + b; { c } }

"#;
    let classes = common::classes_against_kotlinc_module(&[("DestructuredLambdaScope.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// The written body stays a block of its own only after checking: a generic tail after a valueless
/// labeled return is still typed as `Unit`.
#[test]
fn a_generic_tail_after_a_valueless_return_is_still_unit_in_a_destructured_lambda() {
    const SRC: &str = r#"fun <K> materialize(): K = "str" as K

fun box(): String {
    Pair(1, 2).let { (a, b) -> if (a + b == 0) return@let; materialize() }
    return "OK"
}
"#;
    assert_eq!(common::kotlinc_box_result(SRC), "OK");
    common::expect_box_ok_with_stdlib(SRC, "DestructuredUnitTail");
}
