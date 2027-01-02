//! A declared function type reaches the references a `try` results in, where kotlinc casts them.

use super::common;

const SOURCE: &str = include_str!("box_regressions/declaredTypeReachesTryReference.kt");

#[test]
fn a_declared_function_type_casts_a_try_result_reference_like_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "DeclaredTryReference",
        SOURCE,
        "DeclaredTryReferenceKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("the file class differs from kotlinc: {diff}"));
}
