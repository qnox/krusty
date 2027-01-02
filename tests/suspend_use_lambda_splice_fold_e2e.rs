//! A lambda nested in the body of a suspend `use` lambda folds its temporaries when kotlinc
//! expands it, before the `use` body is spliced and the coroutine transformed. The charset
//! temporary of `"…".toByteArray()` in a `forEach` body folds to `getstatic; swap; swap` in
//! both folds, not only the last.
use super::common;

const SOURCE: &str = include_str!("box_regressions/SpliceFoldInSuspendUseLambda.kt");

#[test]
fn a_lambda_nested_in_a_suspend_use_body_is_folded_before_the_body_is_spliced() {
    common::assert_class_code_matches_kotlinc(
        "SpliceFoldInSuspendUseLambda",
        SOURCE,
        "SpliceFoldInSuspendUseLambdaKt",
    );
}
