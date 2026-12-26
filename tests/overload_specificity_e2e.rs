use super::common;
use super::diagnostics_parity_support::{complete_errors, ObservedError};

#[test]
fn a_lambda_result_overload_is_chosen_before_the_count_of_exact_argument_fits() {
    let source = include_str!("box_regressions/overloadByLambdaReturnTypeBeforeExactFit.kt");
    common::expect_box_same_as_kotlinc(source, "overload_by_lambda_return_type_before_exact_fit");
}

#[test]
fn incomparable_declarations_are_ambiguous_however_many_arguments_fit_exactly() {
    let source = "fun f(x: Any, y: Int): String = \"a\"\n\
                  fun f(x: String, y: Number): String = \"b\"\n\
                  fun use(): String = f(\"s\", 1)\n";
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));

    let expected = vec![ObservedError {
        file: "Main.kt".to_string(),
        line: 3,
        column: 21,
        message: "overload resolution ambiguity between candidates:\n\
                  fun f(x: Any, y: Int): String\n\
                  fun f(x: String, y: Number): String"
            .to_string(),
    }];
    assert_eq!(complete_errors(&result.krusty_stderr, true), expected);
    assert_eq!(complete_errors(&result.reference_stderr, true), expected);
}

#[test]
fn incomparable_member_extensions_are_ambiguous_for_explicit_and_implicit_receivers() {
    let source = "class Box\n\
                  class Host {\n\
                  \x20   fun Box.f(x: Any, y: Int): String = \"a\"\n\
                  \x20   fun Box.f(x: String, y: Number): String = \"b\"\n\
                  \x20   fun explicit(b: Box): String = b.f(\"s\", 1)\n\
                  \x20   fun implicit(): String = with(Box()) { f(\"s\", 1) }\n\
                  }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));

    let candidates = "overload resolution ambiguity between candidates:\n\
                      fun Box.f(x: Any, y: Int): String\n\
                      fun Box.f(x: String, y: Number): String";
    let expected = vec![
        ObservedError {
            file: "Main.kt".to_string(),
            line: 5,
            column: 38,
            message: candidates.to_string(),
        },
        ObservedError {
            file: "Main.kt".to_string(),
            line: 6,
            column: 44,
            message: candidates.to_string(),
        },
    ];
    assert_eq!(complete_errors(&result.krusty_stderr, true), expected);
    assert_eq!(complete_errors(&result.reference_stderr, true), expected);
}

#[test]
fn a_member_extension_that_omits_no_default_beats_one_that_omits_a_default() {
    let source = include_str!("box_regressions/memberExtensionOmitsNoDefault.kt");
    common::expect_box_same_as_kotlinc(source, "member_extension_omits_no_default");
}

#[test]
fn a_member_extension_tie_is_refined_by_the_lambda_result_like_an_ordinary_call() {
    let source = include_str!("box_regressions/memberExtensionLambdaResultRefinement.kt");
    common::expect_box_same_as_kotlinc(source, "member_extension_lambda_result_refinement");
}
