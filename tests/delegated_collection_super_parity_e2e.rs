//! Bytecode parity against kotlinc for `super` accesses into a class that delegates a collection.
//!
//! PLATFORM-SPECIFIC: the JVM realizes a collection's members under names and signatures of the
//! Java ones, by bridges the class's own members stand beside. The program itself is the shared
//! one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/superIntoADelegatedCollection.kt");

#[test]
fn super_accesses_into_a_delegated_collection_match_kotlinc_bytes() {
    let parents = common::program_file(SOURCE, "parents.kt");
    let main = common::program_file(SOURCE, "main.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("parents.kt", &parents), ("main.kt", &main)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
