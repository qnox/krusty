use super::common;

const SOURCE: &str = include_str!("box_regressions/propertyReferenceBoxedOverrideGetters.kt");

#[test]
fn property_reference_boxed_override_getters_match_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("PropertyReferenceBoxedOverride.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(SOURCE, "PropertyReferenceBoxedOverride");
}
