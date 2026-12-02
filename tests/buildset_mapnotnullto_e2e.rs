//! `mapNotNullTo(this)` inside `buildSet` is accepted by kotlinc 2.4.21.
//!
//! The destination is the builder receiver `MutableSet<E>`. The lambda `{ it }` on
//! `List<String?>` fixes the element, and a `Set<String>` result agrees with that element.
//! Both compilers' complete diagnostics are compared, including anything either prints on
//! stdout: the same file, line, column, message and order, and the same count. Acceptance is
//! the empty list from both.

use super::common;

fn check(name: &str, source: &str) {
    let result = common::compiler_diagnostics(
        &[("UnifiedPluginsPageStatistics.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty = complete_diagnostics(&result.krusty_stdout, &result.krusty_stderr);
    let kotlinc = complete_diagnostics("", &result.reference_stderr);
    assert_eq!(
        (result.krusty_code, krusty.len(), krusty),
        (result.reference_code, kotlinc.len(), kotlinc),
        "{name}\nkrusty stdout:\n{}\nkrusty stderr:\n{}\nkotlinc stderr:\n{}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
}

#[test]
fn map_not_null_to_build_set_receiver_matches_kotlinc_2_4_21() {
    assert_eq!(
        krusty::kotlin_version::environment_release(),
        krusty::kotlin_version::KotlinVersion::V2_4_21,
        "this differential is pinned to kotlinc 2.4.21"
    );
    check(
        "expression",
        "fun ids(names: List<String?>): Set<String> = buildSet {\n    names.mapNotNullTo(this) { it }\n}\n",
    );
    check(
        "local",
        "fun ids(names: List<String?>): Set<String> {\n    val ids = buildSet {\n        names.mapNotNullTo(this) { it }\n    }\n    return ids\n}\n",
    );
}

/// Errors from both streams, in emission order: stderr first, then any error a compiler wrote
/// to stdout. A successful compile's `ok:` line contributes nothing.
fn complete_diagnostics(stdout: &str, stderr: &str) -> Vec<common::CompilerError> {
    let mut diagnostics = common::compiler_errors(stderr);
    diagnostics.extend(common::compiler_errors(stdout));
    diagnostics
}
