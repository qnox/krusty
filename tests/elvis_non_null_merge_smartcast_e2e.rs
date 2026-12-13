//! `x ?: x!!` leaves `x` non-null: the left operand ran with a non-null `x` and the right one
//! asserted it. kotlinc 2.4.21 accepts the program and reports no diagnostics.

use super::common;

const SOURCE: &str = "\
fun merged(x: Any?): Int {
    val z = x ?: x!!
    return x.hashCode() - z.hashCode()
}

fun mergedByCall(x: String?): Int {
    val z = x ?: x!!.trim()
    return x.length + z.length
}
";

#[test]
fn an_elvis_whose_operands_both_prove_a_value_non_null_smart_casts_it() {
    let result = common::compiler_diagnostics(
        &[("ElvisNonNullMergeSmartCast.kt", SOURCE)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
}
