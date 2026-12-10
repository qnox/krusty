//! kotlinc's declaration comparison ranks `Int` above `Long`, `Short` and `Byte`, and `Short`
//! above `Byte`, for overloads no argument can satisfy as well as for applicable ones: the call is
//! reported against the most specific overload instead of as a list of every candidate. `Long`
//! against `Short` or `Byte` stays unranked.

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

#[test]
fn int_is_the_most_specific_rejected_overload_over_long() {
    assert_errors_match_kotlinc(
        "class N\nfun f(n: Long) = \"L\"\nfun f(n: Int) = \"I\"\nfun use() = f(N())\n",
        &["Main.kt:4:15: argument type mismatch: actual type is 'N', but 'Int' was expected."],
    );
}

#[test]
fn int_is_the_most_specific_rejected_overload_over_short_and_byte() {
    assert_errors_match_kotlinc(
        "class N\nfun s(n: Short) = 1\nfun s(n: Int) = 2\nfun b(n: Int) = 1\nfun b(n: Byte) = 2\n\
         fun use() { s(N()); b(N()) }\n",
        &[
            "Main.kt:6:15: argument type mismatch: actual type is 'N', but 'Int' was expected.",
            "Main.kt:6:23: argument type mismatch: actual type is 'N', but 'Int' was expected.",
        ],
    );
}

#[test]
fn long_is_not_ranked_against_short() {
    assert_errors_match_kotlinc(
        "class N\nfun f(n: Long) = 1\nfun f(n: Short) = 2\nfun use() = f(N())\n",
        &["Main.kt:4:13: none of the following candidates is applicable:"],
    );
}
