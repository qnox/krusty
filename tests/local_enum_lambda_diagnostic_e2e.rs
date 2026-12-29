//! A local `enum class` is rejected. Its entry bodies are still walked for lifted callables before
//! that check runs, so the walk must accept them.
use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn a_local_enum_whose_entry_writes_a_lambda_reports_the_modifier() {
    let source = "fun f() {\n\
                      enum class E { A { fun x() = { 1 } }, B }\n\
                  }\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("LocalEnumEntryLambda.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, errors(&result.reference_stderr));
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        ["modifier 'enum' is not applicable to 'local class'."]
    );
}
