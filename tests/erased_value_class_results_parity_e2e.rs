//! Bytecode and runtime parity against kotlinc for erased generic and function-invocation
//! results typed as nullable or boxed value classes.

use super::common;

fn jvm_source() -> String {
    include_str!("box_regressions/erasedValueClassResults.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline")
}

#[test]
fn erased_value_class_results_match_kotlinc_bytes() {
    let source = jvm_source();
    let classes =
        common::classes_against_kotlinc_module(&[("ErasedValueClassResults.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn erased_value_class_results_run() {
    let source = jvm_source();
    common::expect_box_ok_files_with_stdlib(
        &[("ErasedValueClassResults.kt", &source)],
        "ErasedValueClassResults",
    );
}
