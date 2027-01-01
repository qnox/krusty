//! A class nested in a local class captures an enclosing value only where its own parameters and
//! locals do not shadow it.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/innerClassShadowsEnclosingName.kt");

#[test]
fn a_shadowed_enclosing_name_is_not_captured_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ShadowedInInner",
        PROGRAM,
        &[
            "ShadowedInInnerKt",
            "ShadowedInInnerKt$shadowed$Holder",
            "ShadowedInInnerKt$shadowed$Holder$Item",
            "ShadowedInInnerKt$shadowed$Holder$Item$Part",
            "ShadowedInInnerKt$shadowed$Holder$Sized",
            "ShadowedInInnerKt$captured$Holder",
            "ShadowedInInnerKt$captured$Holder$Item",
        ],
    );
}
