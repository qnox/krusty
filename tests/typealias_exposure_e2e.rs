//! `EXPOSED_TYPEALIAS_EXPANDED_TYPE`: a typealias more permissive than a classifier its expansion
//! mentions. The comparison is kotlinc's complete diagnostic list and count.

use super::common;

const SOURCE: &str = r#"typealias L<T> = List<T>

private class FilePrivate
internal class FileInternal

typealias FileAlias1 = FilePrivate
internal typealias FileAlias2 = FilePrivate
private typealias FileAlias3 = FilePrivate
typealias FileAlias4 = L<FilePrivate>
typealias FileAlias5 = FileInternal
internal typealias FileAlias6 = FileInternal
"#;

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
fn typealias_exposing_a_less_visible_classifier_matches_kotlinc() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("typealiasExposure.kt", SOURCE)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    assert_eq!(
        kotlinc_errors.len(),
        4,
        "kotlinc diagnostics:\n{kotlinc_errors:#?}"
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
}

#[test]
fn a_suppressed_exposure_is_accepted_like_kotlinc() {
    let source = "@file:Suppress(\"EXPOSED_TYPEALIAS_EXPANDED_TYPE\")\n\nprivate class Hidden\n\ntypealias Alias = Hidden\n";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("suppressedExposure.kt", source)],
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    assert_eq!(kotlinc_errors, Vec::<String>::new(), "kotlinc diagnostics");
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "diagnostic list\n{krusty_output}"
    );
}
