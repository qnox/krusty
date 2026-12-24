//! A function declared to return `X?`, where `X` is a value class over a non-null reference,
//! returns the carrier (`String` for `Tag(val name: String)`). A function value's `invoke` hands
//! back the box through the `FunctionN` `Object` slot, so the return unboxes it null-safely, as
//! kotlinc's safe `unbox-impl` call: `checkcast Tag; dup; ifnull; unbox-impl; goto; pop;
//! aconst_null`. Without it the box itself is returned where the carrier is declared, and the
//! verifier rejects the method.

use super::common;

const SRC: &str = include_str!("box_regressions/aNullableValueClassFunctionResultRuns.kt");

#[test]
fn a_nullable_value_class_return_unboxes_a_function_result_like_kotlinc() {
    let built = common::compare_with_kotlinc_plugin(
        "NullableValueClassFunctionResult",
        &common::portable_sources::for_jvm(SRC),
        "NullableValueClassFunctionResultKt",
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let member = "apply-YyfE6XM(";
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc emits apply");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference
    );
}
