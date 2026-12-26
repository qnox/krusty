//! Live operand stack prefixes carried across loops (including `while`, `do...while`, `for`,
//! `run { ... return@run ... }`, and nested `Array` initializers) must save and restore via
//! FixStack markers identically to kotlinc, both within a file and across files.

use super::common;

fn assert_module_matches_kotlinc_and_runs_ok(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    assert_eq!(
        common::compile_and_run_files_with_stdlib(sources).as_deref(),
        Some("OK")
    );
}

#[test]
fn single_file_loops_in_expressions_match_kotlinc() {
    assert_module_matches_kotlinc_and_runs_ok(&[(
        "Main.kt",
        r#"fun sink(a: String, b: Int, c: String): String = "$a$b$c"

fun sinkL(a: Long, b: Int, c: Double): Double = a.toDouble() + b + c

fun testWhile(p: Boolean): String {
    var x = 0
    return sink("a", if (p) { while (x < 2) { x++ }; x } else 0, "c")
}

fun testDoWhile(p: Boolean): String {
    var x = 0
    return sink("a", if (p) { do { x++ } while (x < 2); x } else 0, "c")
}

fun testWhileFalse(p: Boolean): String {
    return sink("a", if (p) { while (false) {}; 1 } else 0, "c")
}

fun testDoWhileFalse(p: Boolean): String {
    var x = 0
    return sink("a", if (p) { do { x++ } while (false); x } else 0, "c")
}

fun testWhileTrueReturn(p: Boolean): Double {
    return sinkL(10L, if (p) { while (true) { return 42.0 }; 0 } else 0, 1.5)
}

fun testWhileBreak(p: Boolean): String {
    var x = 0
    return sink("a", if (p) { while (x < 5) { if (x == 2) break; x++ }; x } else 0, "c")
}

fun testWhileOuterBreak(p: Boolean): Double {
    var acc = 0.0
    var i = 0
    outer@ while (i < 3) {
        i++
        acc += sinkL(10L, if (p) {
            var j = 0
            while (j < 2) {
                if (i == 2) break@outer
                j++
            }
            j
        } else 0, 1.5)
    }
    return acc
}

fun testForRange(p: Boolean): String {
    var s = 0
    return sink("a", if (p) { for (i in 0..2) { s += i }; s } else 0, "c")
}

fun testWhileTryInside(p: Boolean): Double {
    var x = 0
    return sinkL(10L, if (p) {
        while (x < 2) {
            try { x++ } catch (e: Exception) { x += 2 }
        }
        x
    } else 0, 1.5)
}

inline fun inlineBlock(f: () -> Int): Int = f()

fun testInlineReturn(p: Boolean): String =
    sink("a", inlineBlock { if (p) return@inlineBlock 1; 2 }, "c")

fun testRunWhile(): String = sink("a", run {
    var x = 0
    while (x < 3) {
        if (x == 1) return@run 9
        x++
    }
    3
}, "c")

fun testNestedArray(): Array<Array<Int>> = Array(2) { i -> Array(2) { j -> i + j } }

fun testNestedIntArray(): Array<IntArray> = Array(2) { i -> IntArray(2) { j -> i + j } }

fun box(): String {
    if (testWhile(true) != "a2c" || testWhile(false) != "a0c") return "fail while"
    if (testDoWhile(true) != "a2c" || testDoWhile(false) != "a0c") return "fail dowhile"
    if (testWhileFalse(true) != "a1c" || testWhileFalse(false) != "a0c") return "fail whilefalse"
    if (testDoWhileFalse(true) != "a1c" || testDoWhileFalse(false) != "a0c") return "fail dowhilefalse"
    if (testWhileTrueReturn(true) != 42.0 || testWhileTrueReturn(false) != 11.5) return "fail whiletrue"
    if (testWhileBreak(true) != "a2c" || testWhileBreak(false) != "a0c") return "fail break"
    if (testWhileOuterBreak(true) != 13.5 || testWhileOuterBreak(false) != 34.5) return "fail outerbreak"
    if (testForRange(true) != "a3c" || testForRange(false) != "a0c") return "fail for"
    if (testWhileTryInside(true) != 13.5 || testWhileTryInside(false) != 11.5) return "fail try"
    if (testInlineReturn(true) != "a1c" || testInlineReturn(false) != "a2c") return "fail inlinereturn"
    if (testRunWhile() != "a9c") return "fail runwhile"
    if (testNestedArray()[1][1] != 2) return "fail nestedarray"
    if (testNestedIntArray()[1][1] != 2) return "fail nestedintarray"
    return "OK"
}
"#,
    )]);
}

#[test]
fn cross_file_nested_reified_array_matches_kotlinc() {
    assert_module_matches_kotlinc_and_runs_ok(&[
        (
            "lib.kt",
            r#"inline fun <reified T> jaggedArray(x: (Int, Int) -> T): Array<Array<T>> = Array(1) { i ->
    Array(1) { j -> x(i, j) }
}
"#,
        ),
        (
            "main.kt",
            r#"fun box(): String {
    val x1: Array<Array<String>> = jaggedArray<String>() { x, y -> "$x-$y" }
    if (x1[0][0] != "0-0") return "fail 1"

    val x2: Array<Array<Array<String>>> = jaggedArray() { x, y -> arrayOf("$x-$y") }
    if (x2[0][0][0] != "0-0") return "fail 2"

    val x3: Array<Array<IntArray>> = jaggedArray() { x, y -> intArrayOf(x + y + 1) }
    if (x3[0][0][0] != 1) return "fail 3"
    return "OK"
}
"#,
        ),
    ]);
}
