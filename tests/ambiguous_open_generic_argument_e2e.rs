//! An overload call whose candidates differ only where a generic call argument leaves its own type
//! parameter open reports that parameter at the argument's callee, as kotlinc does, instead of an
//! overload ambiguity. An argument with a proper type keeps the ambiguity.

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

const OVERLOADS: &str = "class N\nfun <R> g(): R = TODO()\nfun <R> id(r: R): R = r\n\
                         fun a(n: N) = 1\nfun a(n: Int) = 2\n";

#[test]
fn an_open_generic_argument_is_reported_instead_of_the_overload_ambiguity() {
    assert_errors_match_kotlinc(
        &format!("{OVERLOADS}fun use(): Int = a(g())\n"),
        &["Main.kt:6:20: cannot infer type for type parameter 'R'. Specify it explicitly."],
    );
}

#[test]
fn every_open_formal_of_a_nested_generic_argument_is_reported() {
    assert_errors_match_kotlinc(
        &format!("{OVERLOADS}fun use(): Int = a(id(g()))\n"),
        &[
            "Main.kt:6:20: cannot infer type for type parameter 'R'. Specify it explicitly.",
            "Main.kt:6:23: cannot infer type for type parameter 'R'. Specify it explicitly.",
        ],
    );
}

#[test]
fn an_open_generic_argument_in_a_later_position_is_reported() {
    assert_errors_match_kotlinc(
        "class N\nfun <R> g(): R = TODO()\nfun h(x: Int, n: N) = 1\nfun h(x: Int, n: Int) = 2\n\
         fun use(): Int = h(1, g())\n",
        &["Main.kt:5:23: cannot infer type for type parameter 'R'. Specify it explicitly."],
    );
}

#[test]
fn a_collection_factory_argument_with_an_open_element_type_is_reported() {
    assert_errors_match_kotlinc(
        "fun l(x: List<Int>) = 1\nfun l(x: List<String>) = 2\nfun use(): Int = l(emptyList())\n",
        &["Main.kt:3:20: cannot infer type for type parameter 'T'. Specify it explicitly."],
    );
}

#[test]
fn a_properly_typed_argument_keeps_the_overload_ambiguity() {
    assert_errors_match_kotlinc(
        "class N\nfun a(n: N) = 1\nfun a(n: Int) = 2\nfun use() { val n: Nothing = TODO(); a(n) }\n",
        &["Main.kt:4:38: overload resolution ambiguity between candidates:"],
    );
}

#[test]
fn an_open_generic_extension_argument_is_reported() {
    assert_errors_match_kotlinc(
        "class N\ninline fun <reified R : Any> Int.cv(): R = TODO()\nfun a(n: N) = 1\nfun a(n: Int) = 2\n\
         fun use(): Int = a(0.cv())\n",
        &["Main.kt:5:22: cannot infer type for type parameter 'R'. Specify it explicitly."],
    );
}
