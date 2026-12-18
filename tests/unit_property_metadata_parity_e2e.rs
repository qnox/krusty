//! Bytecode parity against kotlinc for Unit property accessor and constructor `@Metadata` descriptors.
//!
//! Property getters/setters and constructor parameters are value slots, so `@Metadata` signatures
//! must map `Unit` (and type parameters erased to `Unit`) to `Lkotlin/Unit;` rather than `V`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/unitPropertyMetadata.kt");

#[test]
fn unit_property_metadata_matches_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_module(&[("UnitPropertyMetadata.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn unit_property_metadata_runs() {
    common::expect_box_ok_files_with_stdlib(
        &[("UnitPropertyMetadata.kt", SOURCE)],
        "UnitPropertyMetadata",
    );
}
