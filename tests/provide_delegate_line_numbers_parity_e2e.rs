//! Bytecode parity against kotlinc for `LineNumberTable` entries on delegated properties
//! with `provideDelegate` conventions and multi-line delegate initializers.

use super::common;

#[test]
fn provide_delegate_line_numbers_match_kotlinc_bytes() {
    let source = include_str!("box_regressions/provideDelegateDebugLines.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("ProvideDelegateDebugLines.kt", source)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "ProvideDelegateDebugLinesKt");
}
