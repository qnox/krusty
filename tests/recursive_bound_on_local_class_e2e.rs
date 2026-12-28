//! A body-local class may bound its type parameter by a type that names the parameter itself.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/recursiveBoundOnLocalClass.kt");

#[test]
fn a_recursive_bound_on_a_local_class_compiles_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "RecursiveLocalBound",
        PROGRAM,
        &[
            "RecursiveLocalBoundKt",
            "RecursiveLocalBoundKt$own$Ordered",
            "RecursiveLocalBoundKt$nested$Outer",
            "RecursiveLocalBoundKt$nested$Outer$Middle",
            "RecursiveLocalBoundKt$nested$Outer$Middle$Inner",
            "RecursiveLocalBoundKt$anonymous$holder$1",
            "RecursiveLocalBoundKt$anonymous$holder$1$Box",
        ],
    );
}
