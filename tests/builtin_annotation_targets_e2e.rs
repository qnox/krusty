//! A builtin annotation that exists only as a `.kotlin_builtins` declaration, as under the test
//! runner's mock runtime, applies where its own `@Target` allows, exactly as kotlinc decides it.

use super::common;

#[test]
fn a_builtin_annotation_without_a_class_file_is_checked_against_its_declared_targets() {
    let source = "\
class C<out T> {
    fun ok(x: @UnsafeVariance T) {}
    @UnsafeVariance fun misplaced() {}
    val p: @UnsafeVariance T? = null
}
";
    let classpath = crate::mock_runtime_support::mock_runtime_classpath(vec![common::stdlib_jar()]);
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Targets.kt", source)],
        &classpath,
        &["-no-stdlib".to_string()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = common::compiler_errors(&krusty_output);
    let kotlinc = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty, kotlinc, "krusty\n{krusty_output}");
    let rendered = kotlinc
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect::<Vec<_>>();
    assert_eq!(
        rendered,
        ["3:5: this annotation is not applicable to target 'member function'. Applicable targets: type usage"]
    );
}
