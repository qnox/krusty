//! Bytecode parity against kotlinc for delegating an interface to an object written in the delegation clause.
//!
//! PLATFORM-SPECIFIC: the members' JVM signatures are what is compared. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/anInterfaceIsDelegatedToAnAnonymousObject.kt");

#[test]
fn classes_delegating_to_anonymous_objects_match_kotlinc_bytes() {
    let differences = common::classes_against_kotlinc_module(&[("Named.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
