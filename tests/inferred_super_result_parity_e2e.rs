//! Bytecode parity against kotlinc for overrides that infer their result from a `super` access into a delegated member.
//!
//! PLATFORM-SPECIFIC: the members' JVM signatures are what is compared. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aSuperCallOfADelegatedMemberInfersItsResult.kt");

#[test]
fn inferred_results_of_delegated_super_calls_match_kotlinc_bytes() {
    let differences =
        common::classes_against_kotlinc_module(&[("Channel.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
