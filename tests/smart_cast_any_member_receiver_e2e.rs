//! A smart-cast receiver of a member the JVM names on `java/lang/Object` is not cast to the proof.
use super::common;

const SOURCE: &str = include_str!("box_regressions/anyMemberAfterInterfaceProofNeedsNoCast.kt");

#[test]
fn an_any_member_after_an_interface_proof_casts_nothing() {
    common::assert_class_code_matches_kotlinc(
        "anyMemberAfterInterfaceProofNeedsNoCast",
        SOURCE,
        "AnyMemberAfterInterfaceProofNeedsNoCastKt",
    );
}
