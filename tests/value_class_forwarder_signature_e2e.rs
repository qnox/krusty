//! Differential checks for the generic signatures of inherited default members that take or return
//! a value class.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassForwarderSignature.kt");

#[test]
fn a_value_class_forwarder_signs_the_applied_type() {
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    let report = common::classes_against_kotlinc_module(&[("ValueClassForwarder.kt", &source)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
