//! A nested typealias names a class declared in its owner's companion object.
//!
//! The companion class is visible unqualified inside the owner. kotlinc binds the member type to
//! that class. The comparison covers the complete diagnostic list and count, including stdout.

use super::common;

const SOURCE: &str = include_str!("box_regressions/nestedTypealiasCompanionClassifier.kt");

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

#[test]
fn companion_classifier_nested_typealias_matches_kotlinc() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("nestedTypealiasCompanionClassifier.kt", SOURCE)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let krusty_warnings = render(&common::compiler_warnings(&krusty_output));
    let kotlinc_warnings = render(&common::compiler_warnings(&result.reference_stderr));
    let expected: &[&str] = &[];
    assert_eq!(kotlinc_errors, expected, "kotlinc diagnostic list");
    assert_eq!(
        kotlinc_errors.len(),
        expected.len(),
        "kotlinc diagnostic count"
    );
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "diagnostic list\n{krusty_output}"
    );
    assert_eq!(
        krusty_errors.len(),
        kotlinc_errors.len(),
        "diagnostic count"
    );
    assert_eq!(kotlinc_warnings, Vec::<String>::new(), "kotlinc warnings");
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{krusty_output}");
}

#[test]
fn companion_classifier_nested_typealias_runs() {
    common::expect_box_ok_with_stdlib(SOURCE, "nestedTypealiasCompanionClassifier");
}
