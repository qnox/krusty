//! An unsigned value in a string template passes its text to the `StringConcatFactory` call site of
//! JVM target 9 and later, like that of any value class. The box regression covers the program's
//! result and the `StringBuilder` form of the default target.
use super::common;

const SOURCE: &str = include_str!("box_regressions/unsignedValueInATemplate.kt");

#[test]
fn unsigned_template_parts_are_the_arguments_of_kotlincs_call_site() {
    let class = "UnsignedValueInATemplateKt";
    common::byte_diff_against_kotlinc_cp_target(
        "UnsignedValueInATemplate",
        SOURCE,
        class,
        &[common::stdlib_jar()],
        Some("11"),
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
