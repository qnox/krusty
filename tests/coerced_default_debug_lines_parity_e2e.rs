//! Bytecode parity against kotlinc for coerced default parameter expressions.
//!
//! When a parameter default's checked type differs from the parameter's declared type,
//! `fir_lower` wraps the lowered expression in `IrTypeOp::ImplicitCoercion`. Preserving the
//! expression's source position and inline-copy mark on that wrapper keeps `$default` and
//! annotation-impl default-stub `LineNumberTable` entries aligned with `kotlinc`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/coercedDefaultDebugLines.kt");

#[test]
fn coerced_default_parameter_lines_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("CoercedDefaultDebugLines.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn coerced_default_parameter_program_runs() {
    common::expect_box_ok_with_stdlib(SOURCE, "CoercedDefaultDebugLines");
}
