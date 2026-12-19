//! Bytecode and runtime parity against kotlinc for `!!` on a captured `Ref$ObjectRef` cell
//! after a smart-cast check (`checkNotNull` on `Object` before narrowing or unboxing).

use super::common;

const SOURCE: &str = include_str!("box_regressions/sharedCellSmartCastNotNull.kt");

#[test]
fn shared_cell_smart_cast_not_null_matches_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("SharedCellSmartCastNotNull.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn shared_cell_smart_cast_not_null_runs() {
    common::expect_box_ok_files_with_stdlib(
        &[("SharedCellSmartCastNotNull.kt", SOURCE)],
        "SharedCellSmartCastNotNull",
    );
}
