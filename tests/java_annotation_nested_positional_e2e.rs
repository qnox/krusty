//! A positional argument of a Java annotation written as a constructor call (an annotation nested
//! in another annotation's argument) is accepted by kotlinc 2.4. The same argument on a top-level
//! annotation use is an error.

use super::common;

const NESTED: &str = "import jl.Inner
import jl.Outer

@Outer(inner = Inner(1), many = [Inner(2), Inner(b = \"x\")]) class Nested
";

const TOP_LEVEL: &str = "import jl.Inner

@Inner(3) class TopLevel
";

fn library() -> std::path::PathBuf {
    let java = [
        (
            "Inner.java".to_string(),
            "package jl;\npublic @interface Inner { int a() default 1; String b() default \"\"; }\n"
                .to_string(),
        ),
        (
            "Outer.java".to_string(),
            "package jl;\npublic @interface Outer { Inner inner(); Inner[] many() default {}; }\n"
                .to_string(),
        ),
    ];
    common::javac_compile(&java, &[])
        .map(|(dir, _)| dir)
        .expect("javac must build the Java annotation fixture")
}

fn compile(source: &str) -> common::CompilerDiagnosticResult {
    common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", source)],
        &[library()],
        &["-no-reflect".to_string()],
    )
}

/// Krusty's and kotlinc's complete `file:line:column: message` reports: errors, then warnings.
fn reports(result: &common::CompilerDiagnosticResult) -> [(Vec<String>, Vec<String>); 2] {
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |diagnostics: Vec<common::CompilerError>| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    [
        (
            render(common::compiler_errors(&krusty_output)),
            render(common::compiler_errors(&result.reference_stderr)),
        ),
        (
            render(common::compiler_warnings(&krusty_output)),
            render(common::compiler_warnings(&result.reference_stderr)),
        ),
    ]
}

#[test]
fn a_positional_argument_of_a_nested_java_annotation_is_accepted() {
    let result = compile(NESTED);
    assert_eq!(
        (result.krusty_code, result.reference_code),
        (0, 0),
        "krusty: {}{}\nkotlinc: {}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_errors, Vec::<String>::new());
    assert_eq!(kotlinc_warnings, Vec::<String>::new());
}

#[test]
fn a_positional_argument_of_a_top_level_java_annotation_is_an_error_without_the_feature() {
    let result = compile(TOP_LEVEL);
    common::expect_identical_rejection(&result, "top-level Java annotation");
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        kotlinc_errors,
        ["Use.kt:3:8: only named arguments are available for Java annotations."]
    );
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_warnings, Vec::<String>::new());
}

/// A release that does not know `EnforceMissingNamedArgumentsOnJavaAnnotation` leaves the nested
/// argument alone even when the feature is enabled by name.
#[test]
fn enabling_the_unknown_feature_leaves_a_nested_positional_argument_alone() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", NESTED)],
        &[library()],
        &[
            "-no-reflect".to_string(),
            "-XXLanguage:+EnforceMissingNamedArgumentsOnJavaAnnotation".to_string(),
        ],
    );
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
}
