//! kotlinc's `UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE`: a type parameter cannot be
//! bounded by an extension or contextual function type.

use super::common;

/// Compile `source` with both compilers and require the same complete errors and no warnings,
/// which must be the upper bound error at each of `positions` (`line:column`).
fn assert_matches_kotlinc(source: &str, arguments: &[&str], positions: &[&str]) {
    let arguments = arguments
        .iter()
        .map(|argument| argument.to_string())
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Bounds.kt", source)],
        &[common::stdlib_jar()],
        &arguments,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    assert_eq!(
        common::compiler_warnings(&krusty_output),
        common::compiler_warnings(&result.reference_stderr),
        "warnings\n{krusty_output}"
    );
    let rendered = kotlinc_errors
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect::<Vec<_>>();
    let expected = positions
        .iter()
        .map(|position| {
            format!(
                "{position}: extension or contextual function type cannot be used as an upper bound."
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(rendered, expected);
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

#[test]
fn an_extension_function_type_cannot_bound_a_type_parameter() {
    let source = "\
fun <T : Int.() -> Unit> direct() {}
fun <T : (Int.(String) -> Unit)?> nullable() {}
fun <T> constrained() where T : Int.() -> Unit {}
fun <T : suspend Int.() -> Unit> suspending() {}
class Holder<T : Int.() -> Unit> {
    fun <R : String.() -> Int> member() {}
}
interface Contract<T : Int.() -> Unit>
val <T : Int.() -> Unit> T.marker: Int get() = 1
fun outer() {
    fun <L : Int.() -> Unit> local() {}
}
fun <T : () -> Unit> plain() {}
fun <T : (Int) -> Unit> parameter() {}
fun <T : Function1<Int, Unit>> classifier() {}
fun <T : List<Int.() -> Unit>> argument() {}
";
    let positions = [
        "1:10", "2:10", "3:33", "4:10", "5:18", "6:14", "8:24", "9:10", "11:14",
    ];
    assert_matches_kotlinc(source, &[], &positions);
}

#[test]
fn a_contextual_function_type_cannot_bound_a_type_parameter() {
    let source = "\
fun <T : context(Int) () -> Unit> direct() {}
class Holder<T : context(String) (Int) -> Unit>
";
    assert_matches_kotlinc(source, &["-Xcontext-parameters"], &["1:10", "2:18"]);
}
