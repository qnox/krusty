//! Bytecode parity against kotlinc for `Nothing?` and `null`-inferred JVM descriptors and LVT entries.
//!
//! `kotlinc` records `Ljava/lang/Void;` in declaration descriptors and `LocalVariableTable`
//! entries for explicit `Nothing?` and `null`-inferred locals/properties/functions, while
//! keeping an inline type parameter's erased declared type (`Ljava/lang/Object;`) on inline
//! parameter entries even when specialized with `Nothing?` / `null`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/nullLocalVoidDescriptors.kt");

#[test]
fn null_local_void_descriptors_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("NullLocalVoidDescriptors.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn null_local_void_descriptors_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("NullLocalVoidDescriptors.kt", SOURCE)],
        "NullLocalVoidDescriptors",
    );
}
