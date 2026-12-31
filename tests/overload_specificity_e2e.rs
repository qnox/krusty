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

/// A bare name that only the expected type resolves picks the overload whose parameter supplies it,
/// and one that no overload supplies stays an unresolved reference.
#[test]
fn a_context_sensitive_name_picks_the_overload_whose_parameter_supplies_it() {
    let source = "// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType\n\
                  enum class MyEnum { EnumValue1 }\n\
                  open class MyClass { object InheritorObject : MyClass() }\n\
                  fun overload(arg: MyEnum): MyEnum = arg\n\
                  fun overload(arg: MyClass): MyClass = arg\n\
                  fun resolved(): MyEnum = overload(EnumValue1)\n\
                  fun resolvedInObject(): MyClass = overload(InheritorObject)\n\
                  fun unresolved(): MyEnum = overload(Missing)\n";
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-XXLanguage:+ContextSensitiveResolutionUsingExpectedType".to_string()],
    );
}

/// A SAM-converted argument is compared as the function type it converts to, so `Fn<Any, Any>`
/// beats `Fn<String, Any>` and the call is not ambiguous.
#[test]
fn sam_converted_parameters_are_compared_as_function_types() {
    let java = "public interface Fn<T, R> { R apply(T t); }\n";
    let host = "public interface J {\n\
                \x20   String foo(Fn<String, Object> f, Object o);\n\
                \x20   int foo(Fn<Object, Object> f, String s);\n\
                }\n";
    let kotlin = "fun test(j: J): Int = j.foo({ \"\" }, \"\")\n\
                  val bad: Int = \"x\"\n";
    common::assert_error_blocks_match_kotlinc(
        &[("Fn.java", java), ("J.java", host), ("Main.kt", kotlin)],
        &[],
    );
}
