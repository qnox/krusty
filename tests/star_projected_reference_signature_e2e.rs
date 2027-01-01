//! Differential checks for the generic signatures of references to members of projected receivers.

use super::common;

const SOURCE: &str = include_str!("box_regressions/starProjectedReceiverReferenceSignature.kt");

#[test]
fn references_on_projected_receivers_sign_the_captured_parameters_and_results() {
    let report = common::classes_against_kotlinc_module(&[("StarProjectedReference.kt", SOURCE)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
