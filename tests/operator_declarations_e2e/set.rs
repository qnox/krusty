use super::common;

#[test]
fn indexed_assignment_checks_the_written_value_parameter() {
    const SOURCE: &str = r#"
class LastDefault {
    operator fun set(index: Int, value: Int = 0) {}
}
class LastVararg {
    operator fun set(index: Int, vararg value: Int) {}
}
class IndexDefault {
    operator fun set(index: Int = 0, value: Int) {}
}
class IndexVararg {
    operator fun set(vararg index: Int, value: Int) {}
}
class TooFew {
    operator fun set(value: Int = 0) {}
}
operator fun Int.set(index: Int, value: Int = 0) {}
operator fun set(value: Int = 0) {}

open class Defaults {
    open fun set(index: Int, value: Int = 0) {}
}
class Override : Defaults() {
    override operator fun set(index: Int, value: Int) {}
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("IndexedAssignment.kt", SOURCE)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    let output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    assert_eq!(reference.len(), 5, "{}", result.reference_stderr);
    assert_eq!(common::compiler_errors(&output), reference, "{output}");
    assert_ne!(result.krusty_code, 0);
}
