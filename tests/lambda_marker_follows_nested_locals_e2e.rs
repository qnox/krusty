//! A lambda with no local in its outermost scope still lists its `$i$a$` marker after every row its
//! body closed: a catch parameter, and the marker of a call inlined into the `finally`.
use super::common;

const SOURCE: &str = include_str!("box_regressions/lambdaMarkerFollowsNestedBlockLocals.kt");

#[test]
fn lambda_marker_follows_the_rows_of_its_nested_blocks() {
    common::assert_class_code_matches_kotlinc(
        "lambdaMarkerFollowsNestedBlockLocals",
        SOURCE,
        "LambdaMarkerFollowsNestedBlockLocalsKt",
    );
}
