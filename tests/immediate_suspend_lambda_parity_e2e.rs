use super::common;

#[test]
fn immediate_suspend_lambda_matches_kotlinc() {
    let source = include_str!("box_regressions/immediateSuspendLambda.kt");
    let differences =
        common::classes_against_kotlinc_module(&[("ImmediateSuspendLambda.kt", source)])
            .differences();
    assert!(
        differences.is_empty(),
        "expected JVM bytecode identity for immediately invoked suspend lambdas:\n{}",
        differences.join("\n")
    );
    common::expect_box_ok_with_stdlib(source, "ImmediateSuspendLambdaKt");
}
