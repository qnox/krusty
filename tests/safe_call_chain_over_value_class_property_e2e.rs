//! A folded safe-call chain types its receiver temporary by the previous selector, so a value
//! class property in the middle is never `null` there and kotlinc writes no null test for it.
use super::common;

const SOURCE: &str = include_str!("box_regressions/SafeCallChainOverValueClassProperty.kt");

#[test]
fn a_safe_call_chain_over_a_value_class_property_has_one_null_test() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::assert_class_code_matches_kotlinc(
        "SafeCallChainOverValueClassProperty",
        &source,
        "SafeCallChainOverValueClassPropertyKt",
    );
}
