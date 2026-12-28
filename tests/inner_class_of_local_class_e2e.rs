//! An inner class of a local class carries the type parameters of the classes and function around
//! it, and its applications are signed and recorded in metadata as kotlinc writes them.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/innerClassOfGenericLocalClass.kt");

#[test]
fn inner_classes_of_local_classes_are_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "InnerOfLocal",
        PROGRAM,
        &[
            "InnerOfLocalKt",
            "Top",
            "InnerOfLocalKt$unrelated$Holder",
            "InnerOfLocalKt$unrelated$Holder$Item",
            "InnerOfLocalKt$captured$Holder",
            "InnerOfLocalKt$captured$Holder$Item",
            "InnerOfLocalKt$captured$Holder$Item$Part",
            "Top$nested$Holder",
            "Top$nested$Holder$Item",
            "InnerOfLocalKt$nonGeneric$Holder",
            "InnerOfLocalKt$nonGeneric$Holder$Item",
        ],
    );
}
