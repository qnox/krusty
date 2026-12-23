//! Local class and inline-lambda numbering skips repeated visits to shared AST `ExprId`s,
//! such as `when` subject expressions embedded in `in`/`is` conditions and compound-assignment
//! index expressions.

use super::common;

const SOURCE: &str = "\
    inline fun pickStr(block: () -> String): String = block()\n\
    inline fun pickCharSeq(block: () -> CharSequence): CharSequence = block()\n\
    inline fun pickInt(block: () -> Int): Int = block()\n\
    \n\
    fun takeWhileInArray(text: String): String {\n\
    \x20   when (text.takeWhile { it.isLetter() }) {\n\
    \x20       in arrayOf(\"a\") -> return \"OK\"\n\
    \x20   }\n\
    \x20   return \"FAIL\"\n\
    }\n\
    \n\
    fun whenSubjectAndSecondLambda(xs: List<CharSequence>): String {\n\
    \x20   return when (pickCharSeq { \"hit\" }) {\n\
    \x20       is String -> pickStr { \"OK\" }\n\
    \x20       in xs -> \"in\"\n\
    \x20       else -> \"other\"\n\
    \x20   }\n\
    }\n\
    \n\
    fun compoundIndex(arr: IntArray): Int {\n\
    \x20   arr[pickInt { 0 }] += pickInt { 5 }\n\
    \x20   return arr[0]\n\
    }\n\
    \n\
    fun box(): String {\n\
    \x20   if (takeWhileInArray(\"a\") != \"OK\") return \"fail-takeWhile\"\n\
    \x20   if (whenSubjectAndSecondLambda(listOf(\"hit\")) != \"OK\") return \"fail-when\"\n\
    \x20   val arr = intArrayOf(3)\n\
    \x20   if (compoundIndex(arr) != 8) return \"fail-compound\"\n\
    \x20   return \"OK\"\n\
    }\n";

#[test]
fn when_subject_inline_lambda_matches_kotlinc_bytecode() {
    common::byte_diff_against_kotlinc_cp(
        "WhenSubjectLambdaNaming",
        SOURCE,
        "WhenSubjectLambdaNamingKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|error| panic!("{error}"));
    common::expect_box_same_as_kotlinc(SOURCE, "WhenSubjectLambdaNaming");
}
