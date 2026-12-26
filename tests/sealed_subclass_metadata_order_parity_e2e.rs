//! Bytecode and metadata parity against kotlinc for sealed subclass ordering.

use super::common;

const SOURCE: &str = include_str!("box_regressions/sealedSubclassMetadataOrder.kt");

#[test]
fn sealed_subclass_metadata_order_matches_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("SealedSubclassMetadataOrder.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn sealed_subclass_metadata_order_runs() {
    common::expect_box_ok_with_stdlib(SOURCE, "SealedSubclassMetadataOrder");
}
