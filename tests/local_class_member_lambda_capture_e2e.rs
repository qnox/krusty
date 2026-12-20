//! A lambda in a member of a local class takes the class's captured values as captures of its
//! own. Every backend must agree with kotlinc on what the lambda reads and writes through them.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const MEMBER_LAMBDAS: &str =
    include_str!("box_regressions/LocalClassMemberLambdaCapturesField.kt");

#[test]
fn member_lambdas_read_and_write_the_captured_values_on_every_backend() {
    assert_eq!(
        kotlinc_box_result(MEMBER_LAMBDAS),
        "OK",
        "unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(MEMBER_LAMBDAS, "LocalClassMemberLambdaCapturesField");
    expect_native_box(MEMBER_LAMBDAS, "LocalClassMemberLambdaCapturesField", "OK");
}
