//! Bytecode parity against kotlinc for `LineNumberTable` entries on inner and local class
//! primary constructors (`this$0` pre-super store and `super()` delegation lines).

use super::common;

#[test]
fn inner_class_annotated_ctor_lines_match_kotlinc_bytes() {
    let source = include_str!("box_regressions/innerClassAnnotatedCtorLines.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let differences =
        common::classes_against_kotlinc_module(&[("InnerClassAnnotatedCtorLines.kt", &source)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(&source, "InnerClassAnnotatedCtorLinesKt");
}
