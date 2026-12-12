//! An inlined suspend lambda whose value is a block ends the expansion of an expression-bodied
//! `Unit` function without a closing `nop`: the block holds the lambda's lines, not the
//! expression's, so kotlinc gives the `Unit` no line of its own.

use super::common;

const SOURCE: &str = "\
var seen = 0\n\
\n\
suspend inline fun run2(x: Int, action: suspend (Int) -> Unit): Unit = action(x)\n\
\n\
suspend fun check() {\n\
    run2(41) { seen = it + 1 }\n\
}\n\
";

#[test]
fn an_inlined_suspend_lambda_block_ends_without_a_nop_like_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "SuspendInlineLambdaEnd",
        SOURCE,
        "SuspendInlineLambdaEndKt",
        &[common::stdlib_jar(), common::jdk_modules()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("inlined suspend lambda end differs from kotlinc: {diff}"));
}
