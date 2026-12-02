//! A typealias use keeps the alias's own type-argument count when another file's contract
//! names a type that does not resolve. The unresolved contract is that file's diagnostic.
//! It must not make `PyResult<Int>` (one argument) be rechecked as `Result<A, B>` (two).

use super::common;

#[test]
fn an_unresolved_contract_does_not_recheck_a_typealias_as_its_expansion() {
    let sources = [
        (
            "Contract.kt",
            "\
package other
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract
@OptIn(ExperimentalContracts::class)
fun probe(type: Missing?): Boolean {
    contract { returns(true) implies (type is AlsoMissing) }
    return true
}
",
        ),
        (
            "Defs.kt",
            "\
package demo
class Result<out A, out B>
typealias PyResult<T> = Result<T, String>
class Scope
",
        ),
        (
            "Use.kt",
            "\
package use
import demo.PyResult
import demo.Scope
fun ok(s: Scope): PyResult<Int> = null!!
fun bad(s: Scope): PyResult<Int, Int> = null!!
",
        ),
    ];
    let result = common::compiler_diagnostics_with_shared_args(
        &sources,
        &[common::stdlib_jar()],
        &[],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    assert!(
        krusty_errors.iter().any(|error| {
            error.file.ends_with("Use.kt")
                && error.message.contains("type argument")
                && error.message.contains("PyResult")
        }),
        "the over-applied alias must still be reported: {krusty_errors:?}"
    );
    assert!(
        krusty_errors
            .iter()
            .all(|error| !error.message.contains("class Result")),
        "the expanded class is not the written type: {krusty_errors:?}"
    );
}
