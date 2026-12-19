//! A nullable function value adapted to a nullable fun interface stays null.
//!
//! Wrapping the null produces a non-null SAM whose method throws. A non-null function and a
//! lambda literal still become the interface.

use super::common;

const SRC: &str = include_str!("box_regressions/aNullableFunctionValueStaysNullAsAFunInterface.kt");

/// The wrapper is cast to the interface inside the non-null arm, before the null arm joins it.
#[test]
fn a_nullable_function_value_is_cast_to_its_interface_in_the_non_null_arm() {
    // PLATFORM-SPECIFIC: JVM class-byte identity against kotlinc. The program also runs through
    // the shared lanes only once wasm-js accepts it, so it is not in `tests/box_regressions`.
    common::assert_classes_identical_to_kotlinc(
        "NullableSamArm",
        SRC,
        &[
            "NullableSamArmKt",
            "NullableSamArmKt$sam$KRunnable$0",
            "KRunnable",
        ],
    );
}

#[test]
fn a_nullable_function_value_stays_null_under_class_sam_conversion() {
    common::expect_box_same_as_kotlinc_with_args(
        SRC,
        "NullableSamClass",
        &["-Xlambdas=class", "-Xsam-conversions=class"],
    );
}
