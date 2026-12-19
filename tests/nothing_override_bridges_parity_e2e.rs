//! Bytecode and runtime parity against kotlinc for `Nothing` and `Nothing?` override bridges.
//!
//! Bridges to `Nothing` overrides call the `()Ljava/lang/Void;` implementation and adapt the
//! `Void` carrier directly to the supertype's return type (popping for `Unit`, unboxing for
//! primitives, casting non-`Object` references/arrays) rather than throwing `AssertionError`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/nothingOverrideBridges.kt");

#[test]
fn nothing_override_bridges_match_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_module(&[("NothingOverrideBridges.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn nothing_override_bridges_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("NothingOverrideBridges.kt", SOURCE)],
        "NothingOverrideBridges",
    );
}
