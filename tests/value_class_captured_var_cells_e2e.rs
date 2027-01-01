//! The holder a captured value class `var` lives in.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassCapturedVarCells.kt");
const INHERITED: &str = include_str!("box_regressions/valueClassInheritedCapturedVarCell.kt");

#[test]
fn a_captured_value_class_var_lives_in_the_holder_kotlinc_gives_it() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCapturedVarCells",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassCapturedVarCellsKt",
            "ValueClassCapturedVarCellsKt$box$Next",
            "ValueClassCapturedVarCellsKt$box$r$1",
            "ValueClassCapturedVarCellsKt$box$Held",
            "ValueClassCapturedVarCellsKt$box$Fixed",
            "I",
            "S",
        ],
    );
}

#[test]
fn a_local_superclass_takes_the_holder_its_subclass_passes_on() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassInheritedCapturedVarCell",
        &INHERITED.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassInheritedCapturedVarCellKt",
            "ValueClassInheritedCapturedVarCellKt$box$Base",
            "ValueClassInheritedCapturedVarCellKt$box$Sub",
            "ValueClassInheritedCapturedVarCellKt$box$Later",
            "ValueClassInheritedCapturedVarCellKt$box$Counting",
            "ValueClassInheritedCapturedVarCellKt$box$Raising",
            "I",
        ],
    );
}
