//! Local class and inline-lambda numbering skips repeated visits to shared AST `ExprId`s,
//! such as `when` subject expressions embedded in `in`/`is` conditions and compound-assignment
//! index expressions.

use super::common;

const SOURCE: &str = include_str!("box_regressions/whenSubjectLambdaNaming.kt");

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
