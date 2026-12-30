//! Bytecode parity against kotlinc for the box a collection member answers with, used as a
//! reference.
//!
//! PLATFORM-SPECIFIC: the JVM calls the member through the platform collection's signature, whose
//! result is an `Object`. The program itself is the shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/elementsOfOwnCollectionsAsReferences.kt");

#[test]
fn elements_of_own_collections_as_references_match_kotlinc_bytes() {
    let differences = common::classes_against_kotlinc_module(&[("main.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
