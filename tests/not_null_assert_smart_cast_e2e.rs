//! `CHECK_NOT_NULL` (`operand!!`) runs on the un-smart-casted operand before applying any
//! smart-cast unboxing or cast conversion.

use super::common;

const SOURCE: &str = include_str!("box_regressions/notNullAssertBeforeSmartCast.kt");

#[test]
fn not_null_assert_smart_cast_matches_every_class_artifact() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    let classes = common::classes_against_kotlinc_module(&[("NotNullAssertSmartCast.kt", &source)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn not_null_assert_smart_cast_keeps_its_behavior() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::expect_box_same_as_kotlinc(&source, "NotNullAssertSmartCast");
}
