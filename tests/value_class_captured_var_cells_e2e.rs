//! The holder a captured value class `var` lives in.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassCapturedVarCells.kt");

#[test]
fn a_captured_value_class_var_lives_in_the_holder_kotlinc_gives_it() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCapturedVarCells",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassCapturedVarCellsKt",
            "ValueClassCapturedVarCellsKt$box$Next",
            "ValueClassCapturedVarCellsKt$box$r$1",
            "ValueClassCapturedVarCellsKt$box$Base",
            "ValueClassCapturedVarCellsKt$box$Sub",
            "ValueClassCapturedVarCellsKt$box$Held",
            "ValueClassCapturedVarCellsKt$box$Fixed",
            "I",
            "S",
        ],
    );
}
