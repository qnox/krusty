//! A private typealias declared in an object is in scope for uses in that same object.
//!
//! kotlinc 2.4.21 accepts the alias at the property type, the function return type, and the
//! parameter. The comparison is the complete diagnostic list and count, including stdout.

use super::common;

const SOURCE: &str = "\
object Proxy {
    private typealias Endpoint = Pair<String, ByteArray?>
    private val endpoint: Endpoint by lazy { \"a\" to null }
    fun resolve(): Endpoint = endpoint
    fun post(endpoint: Endpoint) = endpoint
}
";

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
fn private_typealias_in_object_is_visible_to_same_object_uses() {
    assert_eq!(
        krusty::kotlin_version::environment_release(),
        krusty::kotlin_version::KotlinVersion::V2_4_21
    );
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ITNProxy.kt", SOURCE)],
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
