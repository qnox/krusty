//! Bytecode parity against kotlinc for members a class inherits from a superclass that delegates
//! them, where they implement an interface the class adds.
//!
//! PLATFORM-SPECIFIC: which bridges the class then writes is a JVM fact. The programs themselves
//! are the shared ones, which run on every target.

use super::common;

const ADDED: &str =
    include_str!("box_regressions/anInheritedDelegationImplementsAnAddedInterface.kt");
const LIBRARY_AND_GENERIC: &str =
    include_str!("box_regressions/anInheritedDelegationImplementsLibraryAndGenericInterfaces.kt");
const GENERIC_MEMBER: &str =
    include_str!("box_regressions/anInheritedGenericMemberImplementsAnAddedInterface.kt");

#[test]
fn an_added_interface_in_either_file_matches_kotlinc_bytes() {
    let declarations = common::program_file(ADDED, "declarations.kt");
    let main = common::program_file(ADDED, "main.kt");
    let differences = common::classes_against_kotlinc_module(&[
        ("declarations.kt", &declarations),
        ("main.kt", &main),
    ])
    .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn added_library_and_generic_interfaces_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(LIBRARY_AND_GENERIC);
    let differences =
        common::classes_against_kotlinc_module(&[("Added.kt", source.as_str())]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_generic_member_implementing_one_with_other_parameter_names_matches_kotlinc_bytes() {
    let differences =
        common::classes_against_kotlinc_module(&[("Generic.kt", GENERIC_MEMBER)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
