//! Bytecode parity against kotlinc for callable references to the members a class has by
//! delegating a collection.
//!
//! PLATFORM-SPECIFIC: a reference reports the JVM signature of the method it names, which the
//! class generates at its own element type. The program itself is the shared one, which runs on
//! every target.

use super::common;

const VALUES: &str = include_str!("box_regressions/referencesToADelegatedCollectionOfValues.kt");
const HELD_BY_A_VALUE_CLASS: &str =
    include_str!("box_regressions/referencesToADelegatedCollectionHeldByAValueClass.kt");

fn assert_kotlinc_bytes(source: &str) {
    let source = common::portable_sources::for_jvm(source);
    let differences =
        common::classes_against_kotlinc_module(&[("main.kt", source.as_str())]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn references_to_delegated_collection_members_match_kotlinc_bytes() {
    assert_kotlinc_bytes(VALUES);
}

#[test]
fn references_to_members_a_value_class_delegates_match_kotlinc_bytes() {
    assert_kotlinc_bytes(HELD_BY_A_VALUE_CLASS);
}
