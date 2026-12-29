//! Bytecode parity against kotlinc for inner and capturing local constructor parameter
//! annotations.
//!
//! `kotlinc` excludes an inner class's synthetic `this$0` from parameter-annotation slot counts
//! while preserving leading annotation slots for a local class's captured-variable parameters.

use super::common;

const SOURCE: &str = include_str!("box_regressions/innerAndLocalCtorParamAnnotations.kt");

#[test]
fn inner_and_local_ctor_param_annotations_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("InnerAndLocalCtorParamAnnotations.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn inner_and_local_ctor_param_annotations_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("InnerAndLocalCtorParamAnnotations.kt", SOURCE)],
        "InnerAndLocalCtorParamAnnotations",
    );
}
