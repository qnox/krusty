//! Bytecode parity against kotlinc for `super` accesses to properties whose accessors carry a
//! value class.
//!
//! PLATFORM-SPECIFIC: the accessor's mangled name and carrier are JVM facts. The program itself is
//! the shared one, which runs on every target.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/aSuperPropertyOfAValueClassReachesItsAccessor.kt");

#[test]
fn super_accesses_to_value_class_properties_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(SOURCE);
    let differences =
        common::classes_against_kotlinc_module(&[("Track.kt", &source)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
