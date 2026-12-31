//! Objects, lambdas and local classes declared inside a class nested in a local class take the
//! names kotlinc gives them.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/objectsInsideClassesOfLocalClasses.kt");

#[test]
fn what_a_class_nested_in_a_local_class_declares_is_named_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "NestedInLocal",
        PROGRAM,
        &[
            "NestedInLocalKt",
            "NestedInLocalKt$box$L",
            "NestedInLocalKt$box$L$M",
            "NestedInLocalKt$box$L$M$obj$1",
            "NestedInLocalKt$box$L$M$local$Deep",
            "NestedInLocalKt$box$L$M$local$Deep$Deeper",
            "NestedInLocalKt$box$L$M$local$Deep$Deeper$obj$1",
        ],
    );
}
