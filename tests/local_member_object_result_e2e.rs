//! A method may read the inferred result of an object member declared by a property of its own
//! local class.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/localMemberObjectResult.kt");

#[test]
fn a_local_member_object_result_is_inferred_before_the_methods_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "LocalMemberObject",
        PROGRAM,
        &[
            "LocalMemberObjectKt$literal$holder$1$Item",
            "LocalMemberObjectKt$literal$holder$1$reader$1",
            "LocalMemberObjectKt$literal$holder$1",
            "LocalMemberObjectKt$local$Holder$Item",
            "LocalMemberObjectKt$local$Holder$reader$1",
            "LocalMemberObjectKt$local$Holder",
            "LocalMemberObjectKt$nested$holder$1$Item",
            "LocalMemberObjectKt$nested$holder$1$outer$1$inner$1",
            "LocalMemberObjectKt$nested$holder$1$outer$1",
            "LocalMemberObjectKt$nested$holder$1",
            "LocalMemberObjectKt",
        ],
    );
}
