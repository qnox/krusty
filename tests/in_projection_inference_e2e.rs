//! What a value of type `T` may not reach through an `in` projection with a lower bound.

use super::common;

#[test]
fn a_nullable_parameter_does_not_fit_a_definitely_non_null_lower_bound() {
    const MAIN: &str = "class Ref<X> {\n\
    var value: X? = null\n\
}\n\
fun <R> put(ref: Ref<R>, value: R) {\n\
    ref.value = value\n\
}\n\
fun <T> rejected(ref: Ref<in T & Any>, value: T) = put(ref, value)\n";
    let result = common::compiler_diagnostics(&[("Main.kt", MAIN)], &[common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "nullable value into a non-null projection");
}
