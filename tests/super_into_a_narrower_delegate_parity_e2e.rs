//! Bytecode parity against kotlinc for `super` accesses of members the named class supplies by
//! interface delegation with narrower types than the interface declares.
//!
//! PLATFORM-SPECIFIC: the member a `super` access names is a JVM descriptor. The program itself is
//! the shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aSuperAccessReachesANarrowerDelegate.kt");

#[test]
fn super_accesses_into_a_delegating_class_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(SOURCE);
    let files = [("Delegates.kt", source.as_str())];
    let differences = common::classes_against_kotlinc_module(&files).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
