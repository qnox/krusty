//! A member signature of a local class names the class's own member classes.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/localClassMemberTypeNames.kt");

#[test]
fn local_class_members_name_their_member_classes_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "LocalMemberTypes",
        PROGRAM,
        &[
            "LocalMemberTypesKt",
            "LocalMemberTypesKt$local$Holder",
            "LocalMemberTypesKt$local$Holder$Item",
            "LocalMemberTypesKt$local$Holder$Item$Part",
            "LocalMemberTypesKt$local$Holder$Other",
            "LocalMemberTypesKt$anonymous$holder$1",
            "LocalMemberTypesKt$anonymous$holder$1$Item",
        ],
    );
}
