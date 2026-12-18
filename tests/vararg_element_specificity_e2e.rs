//! A vararg's element type competes with a fixed parameter in one specificity comparison. A
//! strictly narrower element wins; equal types keep the declaration that has no vararg. The same
//! policy applies to member and top-level overloads, contextual calls, and integer adaptation.

use super::common;

#[test]
fn classpath_contextual_vararg_tie_matches_kotlinc() {
    const LIB: &str = r#"
package dep

class Leaf
class Crate<out T>

fun <T> crate(): Crate<T> = Crate<T>()

fun equal(vararg values: Crate<Leaf>) = "vararg"
fun equal(value: Crate<Leaf>) = "fixed"
"#;
    const MAIN: &str = r#"
import dep.*

fun box(): String {
    val typed: Crate<Leaf> = crate()
    val actual = equal(typed) + "/" + equal(crate())
    return if (actual == "fixed/fixed") "OK" else actual
}
"#;

    let Some(reference_library) = common::kotlinc_library(LIB) else {
        return;
    };
    let reference = common::kotlinc_box_result_with_classpath(MAIN, &[reference_library]);
    assert_eq!(reference, "OK", "kotlinc box() = {reference:?}");
    let Some(actual) = common::expect_box_run_against("classpath_vararg_tie", LIB, MAIN) else {
        return;
    };
    assert_eq!(actual, reference, "krusty and kotlinc box results differ");
}
