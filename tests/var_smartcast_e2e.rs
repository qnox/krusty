//! Flow smart casts on local mutable variables.

use super::common;

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "Main")
}

fn diags(src: &str) -> Vec<String> {
    common::front_end_diagnostics(src, &[], None)
}

fn assert_diagnostics(actual: Vec<String>, expected: &[&str]) {
    assert_eq!(actual.len(), expected.len());
    let actual = actual.iter().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(actual.as_slice(), expected);
}

/// Run the same `box()` source under kotlinc and require both compilers to return `OK`.
fn same_box(stem: &str, src: &str) {
    common::expect_box_same_as_kotlinc(src, stem);
}

/// Reject the same source under both compilers and compare file, line, column, message, count,
/// and order.
fn same_rejection(tag: &str, src: &str) {
    let result = common::compiler_diagnostics(&[("Main.kt", src)], &[]);
    common::expect_identical_rejection(&result, tag);
}

#[test]
fn var_null_check_smart_casts_in_branch() {
    const SRC: &str = "fun f(x: String?): Int {\n\
    var t = x\n\
    if (t != null) {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String {\n\
    if (f(null) != -1) return \"FAIL null\"\n\
    return if (f(\"abc\") == 3) \"OK\" else \"FAIL\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("var null-check smartcast compiles + runs"),
        "OK"
    );
}

#[test]
fn var_early_return_guard_smart_casts_rest_of_block() {
    const SRC: &str = "fun f(x: String?): Int {\n\
    var t = x\n\
    if (t == null) return -1\n\
    return t.length\n\
}\n\
fun box(): String {\n\
    if (f(null) != -1) return \"FAIL null\"\n\
    return if (f(\"abcd\") == 4) \"OK\" else \"FAIL\"\n\
}\n";
    assert_eq!(run(SRC).expect("var guard smartcast compiles + runs"), "OK");
}

#[test]
fn var_contract_guard_smart_casts_through_reassignment() {
    const SRC: &str = "fun parseVersion(rawText: String?): Int {\n\
    var text = rawText\n\
    if (text.isNullOrEmpty()) {\n\
        return -1\n\
    }\n\
    text = text.trim()\n\
    val dash = text.lastIndexOf('-')\n\
    if (dash >= 0) {\n\
        text = text.substring(dash + 1)\n\
    }\n\
    return text.toInt()\n\
}\n\
fun box(): String {\n\
    if (parseVersion(null) != -1) return \"FAIL null\"\n\
    if (parseVersion(\"\") != -1) return \"FAIL empty\"\n\
    return if (parseVersion(\"idea-42\") == 42) \"OK\" else \"FAIL\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("contract-guard var smartcast compiles + runs"),
        "OK"
    );
}

#[test]
fn var_is_check_smart_casts() {
    const SRC: &str = "fun f(x: Any): Int {\n\
    var t = x\n\
    if (t is String) {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String {\n\
    if (f(7) != -1) return \"FAIL int\"\n\
    return if (f(\"abcde\") == 5) \"OK\" else \"FAIL\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("var is-check smartcast compiles + runs"),
        "OK"
    );
}

#[test]
fn later_closure_mutation_does_not_block_an_earlier_smart_cast() {
    const SRC: &str = "fun f(): Int {\n\
    var text: String? = \"abc\"\n\
    if (text != null) {\n\
        val length = text.length\n\
        val mutate = { text = null }\n\
        return length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String = if (f() == 3) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("earlier smart cast compiles and runs"),
        "OK"
    );
}

#[test]
fn closure_created_inside_a_proof_invalidates_later_reads() {
    const SRC: &str = "fun f(): Int {\n\
    var text: String? = \"abc\"\n\
    if (text != null) {\n\
        val mutate = { text = null }\n\
        return text.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["smart cast to 'String' is impossible, because 'text' is a local variable that is mutated in a capturing closure."],
    );
}

#[test]
fn var_smart_cast_visible_in_nested_block() {
    const SRC: &str = "fun f(x: String?, c: Boolean): Int {\n\
    var t = x\n\
    var acc = 0\n\
    if (t != null) {\n\
        while (acc < 1) {\n\
            acc += t.length\n\
        }\n\
        if (c) {\n\
            acc += t.length\n\
        }\n\
    }\n\
    return acc\n\
}\n\
fun box(): String = if (f(\"abc\", true) == 6) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("nested-block var smartcast compiles + runs"),
        "OK"
    );
}

#[test]
fn var_reassignment_to_non_null_keeps_smart_cast() {
    const SRC: &str = "fun f(x: String?): Int {\n\
    var t = x\n\
    if (t != null) {\n\
        t = t.trim()\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String = if (f(\" ab \") == 2) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("non-null reassignment keeps smartcast"),
        "OK"
    );
}

#[test]
fn var_reassignment_in_nested_branch_kills_smart_cast() {
    const SRC: &str = "fun f(c: Boolean): Int {\n\
    var t: String? = \"a\"\n\
    if (t != null) {\n\
        if (c) {\n\
            t = null\n\
        }\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'String?'."],
    );
}

#[test]
fn closure_mutated_var_does_not_smart_cast() {
    const SRC: &str = "fun f(): Int {\n\
    var t: String? = \"a\"\n\
    val l = { t = null }\n\
    if (t != null) {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["smart cast to 'String' is impossible, because 't' is a local variable that is mutated in a capturing closure."],
    );
}

#[test]
fn closure_mutated_var_is_check_reports_failed_cast() {
    const SRC: &str = "fun f(p: String?): Int {\n\
    var t: String? = p\n\
    val l = { t = null }\n\
    if (t is String) {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["smart cast to 'String' is impossible, because 't' is a local variable that is mutated in a capturing closure."],
    );
}

#[test]
fn closure_mutated_var_else_branch_reports_nothing_nullable_receiver() {
    const SRC: &str = "fun f(): Int {\n\
    var t: String? = \"a\"\n\
    val l = { t = null }\n\
    if (t != null) {\n\
    } else {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Nothing?'."],
    );
}

#[test]
fn inline_lambda_write_then_null_check_smart_casts() {
    const SRC: &str = "fun f(p: String?): Int {\n\
    var t: String? = null\n\
    p?.let { t = it }\n\
    if (t != null) {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String {\n\
    if (f(null) != -1) return \"FAIL null\"\n\
    return if (f(\"abc\") == 3) \"OK\" else \"FAIL\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("inline-lambda write then smartcast compiles + runs"),
        "OK"
    );
}

#[test]
fn inline_lambda_write_after_check_kills_smart_cast() {
    const SRC: &str = "fun f(): Int {\n\
    var t: String? = \"a\"\n\
    if (t != null) {\n\
        run { t = null }\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags_stdlib(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'String?'."],
    );
}

#[test]
fn same_rung_null_write_reports_nothing_nullable_receiver() {
    const SRC: &str = "fun f(): Int {\n\
    var t: String? = \"a\"\n\
    if (t != null) {\n\
        t = null\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Nothing?'."],
    );
}

fn diags_stdlib(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(src, &[stdlib], Some(jdk.as_path()))
}

#[test]
fn same_rung_null_write_reports_nothing_nullable_receiver_for_calls() {
    const SRC: &str = "fun f(): Int {\n\
    var t: String? = \"a\"\n\
    if (t != null) {\n\
        t = null\n\
        return t.trim().length + t.substring(1).length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags_stdlib(SRC),
        &[
            "only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Nothing?'.",
            "only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Nothing?'.",
        ],
    );
}

#[test]
fn null_branch_assignment_is_non_null_after_if() {
    const SRC: &str = "class Box(val n: Int)\n\
fun f(x: Box?): Int {\n\
    var b = x\n\
    if (b == null) {\n\
        b = Box(1)\n\
    }\n\
    return b.n\n\
}\n\
fun box(): String = if (f(null) == 1 && f(Box(4)) == 4) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("null-branch assignment smart-casts after if"),
        "OK"
    );
    same_box("null_branch_assignment", SRC);
}

#[test]
fn both_branch_assignments_are_non_null_after_if() {
    const SRC: &str = "class Box(val n: Int)\n\
fun f(c: Boolean): Int {\n\
    var b: Box? = null\n\
    if (c) b = Box(1) else b = Box(2)\n\
    return b.n\n\
}\n\
fun box(): String = if (f(true) == 1 && f(false) == 2) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("both-branch assignment smart-casts after if"),
        "OK"
    );
    same_box("both_branch_assignments", SRC);
}

#[test]
fn one_sided_assignment_stays_nullable_after_if() {
    const SRC: &str = "class Box(val n: Int)\n\
fun f(c: Boolean, x: Box?): Int {\n\
    var b = x\n\
    if (c) b = Box(1)\n\
    return b.n\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Box?'."],
    );
    same_rejection("one_sided_assignment", SRC);
}

#[test]
fn null_write_on_one_edge_drops_the_flow_type() {
    const SRC: &str = "class Box(val n: Int)\n\
fun f(c: Boolean): Int {\n\
    var b: Box? = Box(1)\n\
    if (c) b = null\n\
    return b.n\n\
}\n";
    assert_diagnostics(
        diags(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Box?'."],
    );
    same_rejection("null_write_on_one_edge", SRC);
}

#[test]
fn when_edges_that_agree_are_non_null_after() {
    const SRC: &str = "class Box(val n: Int)\n\
fun f(x: Box?): Int {\n\
    var b = x\n\
    when {\n\
        b == null -> b = Box(2)\n\
        else -> {}\n\
    }\n\
    return b.n\n\
}\n\
fun box(): String = if (f(null) == 2 && f(Box(5)) == 5) \"OK\" else \"FAIL\"\n";
    assert_eq!(run(SRC).expect("when edges agree after the when"), "OK");
    same_box("when_edges_agree", SRC);
}

#[test]
fn else_edge_keeps_an_earlier_assignment() {
    const SRC: &str = "fun f(c: Boolean, x: String?): Int {\n\
    var t = x\n\
    t = \"hello\"\n\
    if (c) {\n\
        t = null\n\
    } else {\n\
        return t.length\n\
    }\n\
    return -1\n\
}\n\
fun box(): String = if (f(false, null) == 5 && f(true, null) == -1) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("else edge keeps the assignment the then edge skipped"),
        "OK"
    );
    same_box("else_edge_keeps_assignment", SRC);
}

#[test]
fn null_branch_assignment_unboxes_a_nullable_primitive() {
    const SRC: &str = "fun f(x: Int?): Int {\n\
    var n = x\n\
    if (n == null) n = 7\n\
    return n + 1\n\
}\n\
fun box(): String = if (f(null) == 8 && f(2) == 3) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("nullable primitive assignment smart-casts after if"),
        "OK"
    );
}

#[test]
fn operator_after_null_branch_assignment() {
    const SRC: &str = "fun box(): String {\n\
    val result = mutableMapOf<String, MutableList<Int>>()\n\
    val key = \"k\"\n\
    var list = result[key]\n\
    if (list == null) {\n\
        list = mutableListOf()\n\
        result[key] = list\n\
    }\n\
    list += 1\n\
    return if (result[key]?.single() == 1) \"OK\" else \"fail\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("operator applies to the joined non-null type"),
        "OK"
    );
}

#[test]
fn nothing_branch_leaves_the_other_edge() {
    const SRC: &str = "fun f(x: String?): Int {\n\
    var t = x\n\
    if (t == null) {\n\
        throw IllegalStateException()\n\
    }\n\
    return t.length\n\
}\n\
fun box(): String = if (f(\"ab\") == 2) \"OK\" else \"FAIL\"\n";
    assert_eq!(
        run(SRC).expect("Nothing branch is not part of the join"),
        "OK"
    );
    same_box("nothing_branch", SRC);
}

#[test]
fn finally_keeps_the_value_a_skipped_assignment_does_not_replace() {
    const SRC: &str = "fun box(): String {\n\
    var result = \"fail\"\n\
    try {\n\
        var x: Any = 42\n\
        try {\n\
            try {\n\
                throw Error()\n\
            } finally {\n\
                x = \"OK\"\n\
            }\n\
            x = 117\n\
        } finally {\n\
            result = x.toString()\n\
        }\n\
    } catch (_: Throwable) { }\n\
    return result\n\
}\n";
    assert_eq!(
        run(SRC).expect("finally reads the assignment that ran"),
        "OK"
    );
}

#[test]
fn finally_keeps_the_value_when_a_throwing_finally_skips_the_next_assignment() {
    const SRC: &str = "fun box(): String {\n\
    var result = \"fail\"\n\
    try {\n\
        var x: Any = 42\n\
        try {\n\
            try {\n\
                x = \"OK\"\n\
            } finally {\n\
                throw Error()\n\
            }\n\
            x = 117\n\
        } finally {\n\
            result = x.toString()\n\
        }\n\
    } catch (_: Throwable) { }\n\
    return result\n\
}\n";
    assert_eq!(
        run(SRC).expect("throwing finally skips the dead assignment"),
        "OK"
    );
}

#[test]
fn cast_to_nothing_in_try_still_returns_from_the_catch() {
    const SRC: &str = "fun box(): String {\n\
    try {\n\
        null as Nothing\n\
    } catch (_: ClassCastException) {\n\
        return \"OK\"\n\
    } catch (_: NullPointerException) {\n\
        return \"OK\"\n\
    }\n\
    return \"Fail\"\n\
}\n";
    assert_eq!(run(SRC).expect("catch returns after null as Nothing"), "OK");
}

#[test]
fn nullable_receiver_extension_call_reports_unsafe_call() {
    const SRC: &str = "fun f(s: String?): Int {\n\
    return s.trim().length\n\
}\n";
    assert_diagnostics(
        diags_stdlib(SRC),
        &["only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'String?'."],
    );
}

#[test]
fn closure_mutated_var_reports_failed_cast_for_member_and_extension_calls() {
    const SRC: &str = "fun f(p: String?): Int {\n\
    var t: String? = p\n\
    val l = { t = null }\n\
    if (t != null) {\n\
        return t.length + t.trim().length\n\
    }\n\
    return -1\n\
}\n";
    assert_diagnostics(
        diags_stdlib(SRC),
        &[
            "smart cast to 'String' is impossible, because 't' is a local variable that is mutated in a capturing closure.",
            "smart cast to 'String' is impossible, because 't' is a local variable that is mutated in a capturing closure.",
        ],
    );
}

#[test]
fn closure_writes_of_the_smart_cast_type_keep_it_stable() {
    same_box(
        "closure_write_conforming",
        include_str!("box_regressions/closureWriteConformingSmartCast.kt"),
    );
}

#[test]
fn string_builder_closure_writes_of_the_smart_cast_type_keep_it_stable() {
    same_box(
        "closure_write_conforming_string_builder",
        include_str!("box_regressions/closureWriteConformingSmartCastStringBuilder.kt"),
    );
}

#[test]
fn closure_writes_outside_the_smart_cast_type_decline_it() {
    const SRC: &str = "open class Base { fun base(): Int = 1 }\n\
fun nullableValueWrite(next: Base?): Int {\n\
    var value: Base? = Base()\n\
    val replace = { value = next }\n\
    if (value != null) {\n\
        replace()\n\
        return value.base()\n\
    }\n\
    return -1\n\
}\n\
fun oneNullWrite(): Int {\n\
    var text: String? = \"abc\"\n\
    val replace = { text = null; text = \"a\" }\n\
    if (text != null) {\n\
        return text.length\n\
    }\n\
    return -1\n\
}\n\
fun localFunctionWritesNull(): Int {\n\
    var text: String? = \"abc\"\n\
    fun reset() { text = null }\n\
    if (text != null) {\n\
        reset()\n\
        return text.length\n\
    }\n\
    return -1\n\
}\n";
    same_rejection("closure_write_not_conforming", SRC);
}

#[test]
fn type_tests_of_ordinary_casts_keep_captured_locals_at_their_declared_type() {
    const SOURCE: &str = r#"fun captured(input: Any?): Int {
    var x = input
    val mutate = { x = null }
    val size = if ((x as Any?) is String) x.length else 0
    mutate()
    return size
}

fun capturedNullable(input: CharSequence?): Int {
    var x = input
    val mutate = { x = null }
    val size = if ((x as Any?) is String) x.length else 0
    mutate()
    return size
}

fun capturedNonNullWrites(input: CharSequence?): Int {
    var x = input
    val mutate = { x = StringBuilder("second") }
    val size = if ((x as Any?) is String) x.length else 0
    mutate()
    return size
}

fun stable(input: CharSequence?): Int =
    if ((input as Any?) is String) input.length else 0
"#;
    let result = common::compiler_diagnostics(&[("CapturedCast.kt", SOURCE)], &[]);
    common::expect_identical_rejection(&result, "type tests of ordinary casts on captured locals");
    let expected = |line, column, message: &str| common::CompilerError {
        file: "CapturedCast.kt".to_owned(),
        line,
        column,
        message: message.to_owned(),
    };
    const UNSAFE: &str =
        "only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'CharSequence?'.";
    assert_eq!(
        common::compiler_errors(&result.reference_stderr),
        [
            expected(
                4,
                45,
                "unresolved reference 'length' on receiver of type 'Any?'."
            ),
            expected(12, 44, UNSAFE),
            expected(20, 44, UNSAFE),
        ]
    );
}

/// A nested `if` or local function that never writes the variable must not drop the smart cast
/// proved by `if (row == null) row = item`. Both compilers accept the program and report nothing.
#[test]
fn nested_type_test_keeps_an_outer_var_smart_cast() {
    const SRC: &str = "interface Row { val n: Int }\n\
class Item(override val n: Int) : Row\n\
open class Mark\n\
fun afterNestedTypeTest(target: Any): Int {\n\
    var row: Row? = null\n\
    if (row == null) row = Item(3)\n\
    return run {\n\
        if (target is Mark) target.hashCode()\n\
        row.n\n\
    }\n\
}\n\
fun afterLocalTypeTest(target: Any): Int {\n\
    var row: Row? = null\n\
    if (row == null) row = Item(4)\n\
    fun local(): Int {\n\
        if (target is Mark) target.hashCode()\n\
        return row.n\n\
    }\n\
    if (local() != 4) return -1\n\
    return row.n\n\
}\n\
fun box(): String {\n\
    if (afterNestedTypeTest(Mark()) != 3) return \"block\"\n\
    if (afterLocalTypeTest(Mark()) != 4) return \"local\"\n\
    return \"OK\"\n\
}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", SRC)], &[]);
    assert_eq!(
        (
            result.krusty_code,
            common::compiler_errors(&result.krusty_stderr),
            common::compiler_errors(&result.krusty_stdout),
        ),
        (0, Vec::<common::CompilerError>::new(), Vec::new()),
        "krusty: {}{}",
        result.krusty_stdout,
        result.krusty_stderr
    );
    assert_eq!(
        (
            result.reference_code,
            common::compiler_errors(&result.reference_stderr),
        ),
        (0, Vec::<common::CompilerError>::new()),
        "kotlinc: {}",
        result.reference_stderr
    );
    same_box("nested_type_test_keeps_var_smart_cast", SRC);
}

/// A nested write of null still ends the smart cast. The diagnostic list matches kotlinc.
#[test]
fn nested_null_write_still_ends_the_smart_cast() {
    const SRC: &str = "fun nestedNullWrite(): Int {\n\
    var text: String? = \"abc\"\n\
    if (text != null) {\n\
        run { text = null }\n\
        return text.length\n\
    }\n\
    return -1\n\
}\n";
    same_rejection("nested_null_write_ends_smart_cast", SRC);
}
