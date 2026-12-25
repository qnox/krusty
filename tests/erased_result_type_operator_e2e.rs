//! A type operator over a generic call that leaves an erased reference slot (`m["k"] as? String`,
//! `m["k"] is String`, `m["k"] as String`) tests or casts that slot directly, as kotlinc does: the
//! substituted result type's own `checkcast` is not written first. A named binding of the same
//! call still converts to its declared type.

use super::common;

const SRC: &str =
    include_str!("box_regressions/aTypeOperatorOverAnErasedCallResultKeepsItsSemantics.kt");

#[test]
fn a_type_operator_tests_an_erased_call_result_directly_like_kotlinc() {
    let built = common::compare_with_kotlinc_plugin(
        "ErasedResultTypeOperator",
        SRC,
        "Ops",
        &[common::stdlib_jar(), common::jdk_modules()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    for method in [
        " safeCast(",
        " test(",
        " notTest(",
        " cast(",
        " element(",
        " picked(",
        " inlined(",
        " subject(",
    ] {
        let reference = common::method_instructions(&built.reference, method);
        assert!(!reference.is_empty(), "kotlinc writes Ops.{method}");
        assert_eq!(
            common::method_instructions(&built.krusty, method),
            reference,
            "Ops.{method}"
        );
    }
}

#[test]
fn a_type_operator_over_an_erased_call_result_keeps_its_semantics() {
    common::expect_box_same_as_kotlinc(SRC, "ErasedResultTypeOperator");
}

#[test]
fn a_class_testing_erased_call_results_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk("ErasedResultTypeOperator", SRC, &["Ops"]);
}
