//! Bytecode parity against kotlinc for `super` calls into delegated members that carry `Unit`.
//!
//! PLATFORM-SPECIFIC: the members' JVM signatures are what is compared. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/superIntoADelegatedMemberCarryingUnit.kt");

#[test]
fn super_calls_carrying_unit_match_kotlinc_bytes() {
    let differences = common::classes_against_kotlinc_module(&[("Echo.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
