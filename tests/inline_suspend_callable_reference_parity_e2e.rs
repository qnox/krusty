use super::common;

#[test]
fn inline_suspend_callable_reference_matches_kotlinc() {
    let source = include_str!("box_regressions/inlineSuspendCallableReference.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("InlineSuspendCallableReference.kt", source)])
            .differences();
    assert!(
        differences.is_empty(),
        "expected JVM bytecode identity for spliced suspend callable references:\n{}",
        differences.join("\n")
    );
    common::expect_box_ok_with_stdlib(source, "InlineSuspendCallableReferenceKt");
}
