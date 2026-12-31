//! An unsigned value in a string template passes its text to the `StringConcatFactory` call site of
//! JVM target 9 and later, like that of any value class. The box regression covers the program's
//! result and the `StringBuilder` form of the default target.
use super::common;

#[test]
fn unsigned_template_parts_are_the_arguments_of_kotlincs_call_site() {
    assert_call_sites_match(
        "UnsignedValueInATemplate",
        include_str!("box_regressions/unsignedValueInATemplate.kt"),
    );
}

/// The value of a type parameter is passed as its box, at the type of the slot it came from.
#[test]
fn type_parameter_template_parts_are_the_arguments_of_kotlincs_call_site() {
    assert_call_sites_match(
        "BoundedTypeParameterInATemplate",
        include_str!("box_regressions/boundedTypeParameterInATemplate.kt"),
    );
}

fn assert_call_sites_match(stem: &str, source: &str) {
    let source = source.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let class = format!("{stem}Kt");
    common::byte_diff_against_kotlinc_cp_target(
        stem,
        &source,
        &class,
        &[common::stdlib_jar()],
        Some("11"),
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
