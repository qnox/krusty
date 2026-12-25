//! Rejected-call argument recovery solves only generic formals whose inferred bindings satisfy
//! their declared upper bounds, so an out-of-bounds argument still reports its mismatch.

use super::common;
use krusty::kotlin_version::{environment_release, KotlinVersion};

const JAVA: &str = "\
public class JClass {
    public static <Y, X extends Inv<? super Y>> X foo(Y y, X x) { return null; }
}
";

const KOTLIN: &str = "\
class A
interface Inv<E>

fun main(aInv: Inv<A>, a: A?) {
    JClass.foo(a, aInv)
}
";

#[test]
fn out_of_bounds_inferred_argument_keeps_its_argument_type_mismatch_against_kotlinc() {
    // Kotlin 2.4.21 reports a whole-call `type mismatch` before 2.5.0's argument-level diagnostic.
    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }

    let result = common::compiler_diagnostics(&[("JClass.java", JAVA), ("Main.kt", KOTLIN)], &[]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    let krusty_warnings = common::compiler_warnings(&krusty_output);
    let kotlinc_warnings = common::compiler_warnings(&result.reference_stderr);
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    assert!(kotlinc_warnings.is_empty());
    let rendered = kotlinc_errors
        .iter()
        .map(|error| {
            format!(
                "{}:{}:{}: {}",
                error.file, error.line, error.column, error.message
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rendered,
        vec![
            "Main.kt:5:19: argument type mismatch: actual type is 'Inv<A>', but 'Inv<in A?>!' was expected."
        ]
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}
