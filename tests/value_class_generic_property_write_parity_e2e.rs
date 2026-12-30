//! Bytecode parity against kotlinc for assigning a value class to a property of a generic or
//! supertype slot.
//!
//! PLATFORM-SPECIFIC: the box a JVM slot takes is a JVM fact. The program itself is the shared
//! one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aValueClassIsAssignedToAGenericProperty.kt");

#[test]
fn value_class_writes_to_generic_properties_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(SOURCE);
    let differences = common::classes_against_kotlinc_module(&[("Cell.kt", &source)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
