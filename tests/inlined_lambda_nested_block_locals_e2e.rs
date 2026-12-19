//! A local declared in a block nested in an inlined `with`, `let` or `run` lambda closes with that
//! block, ahead of the lambda's own `$i$a$` marker and the locals of its outermost scope, as
//! kotlinc orders the `LocalVariableTable`.

use super::common;

const SRC: &str = include_str!("box_regressions/inlinedLambdaNestedBlockLocals.kt");

#[test]
fn nested_block_locals_close_before_the_lambda_marker_like_kotlinc() {
    // PLATFORM-SPECIFIC: compare the entire JVM classfile, including its local-variable table.
    let source =
        krusty::conformance::prepare_test_source(SRC, krusty::conformance::TestTarget::Jvm);
    let (declarations, _) = source
        .split_once("\nfun box")
        .expect("whole fixture has box");
    common::assert_classes_identical_to_kotlinc(
        "InlinedLambdaNestedBlockLocals",
        declarations,
        &["InlinedLambdaNestedBlockLocalsKt"],
    );
}

#[test]
fn nested_block_locals_in_an_inlined_lambda_run_like_kotlinc() {
    let source =
        krusty::conformance::prepare_test_source(SRC, krusty::conformance::TestTarget::Jvm);
    common::expect_box_same_as_kotlinc(&source, "inlined_lambda_nested_block_locals");
}
