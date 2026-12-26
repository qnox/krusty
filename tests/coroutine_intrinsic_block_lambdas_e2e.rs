//! `suspendCoroutine` and `suspendCoroutineUninterceptedOrReturn` declare their block
//! `crossinline`, so kotlinc writes every lambda and SAM conversion inside it as a class, although
//! the block itself is inlined in place.
use super::common;

const SOURCE: &str = include_str!("box_regressions/coroutineIntrinsicBlockLambdas.kt");

#[test]
fn lambdas_in_a_coroutine_intrinsic_block_are_classes_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Blocks.kt", SOURCE)]);
    assert!(
        classes.reference.contains_key("BlocksKt$unintercepted$2$1"),
        "kotlinc writes the block's lambda as a class"
    );
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn a_coroutine_intrinsic_block_with_lambdas_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "coroutine_intrinsic_block_lambdas");
}
