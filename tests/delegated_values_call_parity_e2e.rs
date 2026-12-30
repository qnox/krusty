//! Bytecode parity against kotlinc for calls on a class that delegates a collection of value-class
//! elements.
//!
//! PLATFORM-SPECIFIC: the JVM realizes a collection's members under names and signatures of the
//! Java ones, and names a member after the value classes in its signature. The program itself is
//! the shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/membersOfADelegatedCollectionOfValues.kt");

#[test]
fn calls_on_a_delegated_collection_of_values_match_kotlinc_bytes() {
    let parents = common::program_file(SOURCE, "parents.kt");
    let main = common::program_file(SOURCE, "main.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("parents.kt", &parents), ("main.kt", &main)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
