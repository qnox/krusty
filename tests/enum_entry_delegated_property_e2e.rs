//! A delegated property of an enum entry's body, and a delegated local of its methods, check and
//! lower like any class member's: the entry's subclass holds the delegate and owns the metadata.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/enumEntryDelegatedProperty.kt");
const STEM: &str = "enumEntryDelegatedProperty";

#[test]
fn an_enum_entry_body_declares_delegated_properties() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    for class in ["En", "En$E1", "En$E2", "Named"] {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
