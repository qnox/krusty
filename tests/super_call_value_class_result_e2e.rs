//! A `super` call reads a value class result as the member's declaration represents it.

use super::common;

#[test]
fn a_super_call_reads_a_value_class_result_as_kotlinc_does() {
    let source = include_str!("box_regressions/superCallValueClassResult.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::assert_classes_identical_to_kotlinc(
        "superCallValueClassResult",
        &source,
        &["Base", "Holder", "Named", "Derived", "Held"],
    );
}
