//! A call whose only candidate rejects its arguments keeps that declaration's result type, so the
//! expected type of the call's context is checked against it as well: kotlinc reports the
//! return, initializer or argument mismatch of the context along with the argument mismatch.

use krusty::kotlin_version::{Quirk, ReferenceProfile, environment_release};

use super::common;

fn render(diagnostics: &[common::CompilerError]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            format!(
                "{}:{}:{}: {}",
                diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
            )
        })
        .collect()
}

/// Compile `source` with both compilers and require the same complete errors, which must be
/// `expected`.
fn assert_errors_match_kotlinc(source: &str, expected: &[&str]) {
    let result = common::compiler_diagnostics(&[("Main.kt", source)], &[common::stdlib_jar()]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let expected = expected
        .iter()
        .map(|line| (*line).to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        render(&common::compiler_errors(&result.reference_stderr)),
        expected,
        "kotlinc\n{}",
        result.reference_stderr
    );
    assert_eq!(
        render(&common::compiler_errors(&krusty_output)),
        expected,
        "krusty\n{krusty_output}"
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

const DECLARATIONS: &str = "class N\nfun f(n: Int): String = \"s\"\n";

#[test]
fn a_rejected_call_in_a_return_position_meets_the_return_type() {
    assert_errors_match_kotlinc(
        &format!("{DECLARATIONS}fun use(): Int = f(N())\n"),
        &[
            "Main.kt:3:18: return type mismatch: expected 'Int', actual 'String'.",
            "Main.kt:3:20: argument type mismatch: actual type is 'N', but 'Int' was expected.",
        ],
    );
}

#[test]
fn a_rejected_call_in_an_initializer_meets_the_declared_type() {
    // Before 2.5 the mismatch is anchored at the `=`; from 2.5 it points at the called name
    // ([`Quirk::ValueMismatchUsesOuterExpressionSpan`]).
    let column = if ReferenceProfile::of_release(environment_release())
        .has(Quirk::ValueMismatchUsesOuterExpressionSpan)
    {
        24
    } else {
        26
    };
    let initializer = format!(
        "Main.kt:3:{column}: initializer type mismatch: expected 'Int', actual 'String'."
    );
    assert_errors_match_kotlinc(
        &format!("{DECLARATIONS}fun use() {{ val x: Int = f(N()) }}\n"),
        &[
            &initializer,
            "Main.kt:3:28: argument type mismatch: actual type is 'N', but 'Int' was expected.",
        ],
    );
}

#[test]
fn a_rejected_call_used_as_an_argument_meets_its_parameter() {
    assert_errors_match_kotlinc(
        &format!("{DECLARATIONS}fun take(n: Int) = n\nfun use() {{ take(f(N())) }}\n"),
        &[
            "Main.kt:4:18: argument type mismatch: actual type is 'String', but 'Int' was expected.",
            "Main.kt:4:20: argument type mismatch: actual type is 'N', but 'Int' was expected.",
        ],
    );
}

#[test]
fn a_rejected_call_whose_result_fits_reports_only_the_argument() {
    assert_errors_match_kotlinc(
        &format!("{DECLARATIONS}fun use(): String = f(N())\n"),
        &["Main.kt:3:23: argument type mismatch: actual type is 'N', but 'Int' was expected."],
    );
}
