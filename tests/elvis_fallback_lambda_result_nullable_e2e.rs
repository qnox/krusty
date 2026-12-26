use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

/// The fallback of `cached ?: runIt { lookup() }` is the elvis call's second argument: its lambda
/// result variable may take the nullable `Info?`, and the elvis joins to `Info?` as kotlinc does.
#[test]
fn an_elvis_fallback_lambda_may_return_a_nullable_value() {
    let source = include_str!("box_regressions/elvisFallbackLambdaResultStaysNullable.kt");
    common::expect_box_same_as_kotlinc(source, "elvis_fallback_lambda_result_nullable");
}

/// An elvis fallback that is itself an error is typed once, so its diagnostic is reported once at
/// kotlinc's position.
#[test]
fn an_elvis_fallback_error_is_reported_once() {
    let source = "fun fallbackError(n: Long?): Long {\n    val value = n ?: missing()\n    return value\n}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let expected = vec![ObservedError {
        file: "Main.kt".to_string(),
        line: 2,
        column: 22,
        message: "unresolved reference 'missing'.".to_string(),
    }];
    assert_eq!(krusty, expected);
    assert_eq!(errors(&result.reference_stderr), expected);
}
