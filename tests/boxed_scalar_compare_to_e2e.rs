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

#[test]
fn compare_to_on_a_type_parameter_bounded_by_a_scalar_matches_kotlinc() {
    let source = include_str!("box_regressions/scalarBoundedTypeParameterCompareTo.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::assert_classes_identical_to_kotlinc(
        "ScalarBoundedCompareTo",
        &source,
        &["ScalarBoundedCompareToKt", "Wrapped"],
    );
}
