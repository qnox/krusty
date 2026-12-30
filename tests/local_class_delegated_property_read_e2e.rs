//! A method of a local class may use the inferred type of a delegated property.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/localClassDelegatedPropertyRead.kt");

#[test]
fn a_local_class_method_uses_an_inferred_delegated_property_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "LocalDelegateRead",
        PROGRAM,
        &[
            "Cell",
            "Label",
            "LocalDelegateReadKt$anonymous$holder$1",
            "LocalDelegateReadKt$inner$Holder$Item",
            "LocalDelegateReadKt$inner$Holder",
            "LocalDelegateReadKt$member$Holder",
            "LocalDelegateReadKt$mutable$Counter",
            "LocalDelegateReadKt$suppressed$Holder",
            "LocalDelegateReadKt",
        ],
    );
}
