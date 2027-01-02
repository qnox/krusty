//! Bytecode parity against kotlinc for interface-delegation forwarders that hand an unsigned
//! parameter to a member taking a type parameter.
//!
//! PLATFORM-SPECIFIC: the class a forwarder boxes its argument with is a JVM fact. The program
//! itself is the shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aDelegatedMemberForwardsAnUnsignedArgument.kt");

#[test]
fn forwarders_over_unsigned_arguments_match_kotlinc_bytes() {
    let differences =
        common::classes_against_kotlinc_module(&[("Delegates.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
