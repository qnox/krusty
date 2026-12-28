//! `compareTo` on a platform-typed scalar (a lambda parameter of a generic Java-style parameter)
//! is the builtin comparison kotlinc compiles: each operand is unboxed through its own wrapper
//! (`Number.longValue`, `Character.charValue`, ...) and compared by `Intrinsics.compare` or the
//! wrapper's static `compare`. The shared portable regression is compared whole, byte for byte.

use super::common;

#[test]
fn scalar_compare_to_in_a_generic_lambda_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "BoxedScalarCompareTo",
        include_str!("box_regressions/boxedScalarCompareToInLambda.kt"),
        &["BoxedScalarCompareToKt"],
    );
}
