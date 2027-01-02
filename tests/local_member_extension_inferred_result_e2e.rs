//! A member extension of a local class or anonymous object may infer its result, and is still
//! called on the instance that declares it.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/localMemberExtensionInferredResult.kt");

#[test]
fn a_local_member_extension_with_an_inferred_result_is_called_on_its_owner() {
    assert_eq!(
        kotlinc_box_result(PROGRAM),
        "OK",
        "unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(PROGRAM, "LocalMemberExtensionInferredResult");
    expect_native_box(PROGRAM, "LocalMemberExtensionInferredResult", "OK");
}
