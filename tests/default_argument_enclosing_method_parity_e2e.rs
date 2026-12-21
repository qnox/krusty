//! Bytecode parity against kotlinc for classes declared inside default-argument expressions.

use super::common;

const SOURCE: &str = include_str!("box_regressions/defaultArgumentEnclosingMethod.kt");

#[test]
fn default_argument_enclosing_method_matches_kotlinc_bytes() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let classes =
        common::classes_against_kotlinc_module(&[("DefaultArgumentEnclosingMethod.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn default_argument_enclosing_method_program_runs() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::expect_box_ok_with_stdlib(&source, "DefaultArgumentEnclosingMethod");
}
