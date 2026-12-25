//! An annotation whose use-site target the declaration cannot take is reported under kotlinc's
//! names: `INAPPLICABLE_PARAM_TARGET`, `INAPPLICABLE_TARGET_ON_PROPERTY` and
//! `INAPPLICABLE_TARGET_PROPERTY_IMMUTABLE`, with kotlinc's wording at kotlinc's position.

use super::common;

const ANNOTATION: &str = "@Target(AnnotationTarget.PROPERTY_SETTER, AnnotationTarget.FIELD, \
    AnnotationTarget.PROPERTY, AnnotationTarget.VALUE_PARAMETER, AnnotationTarget.CLASS, \
    AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY_GETTER)\nannotation class A\n";

fn assert_matches_kotlinc(body: &str) {
    let source = format!("{ANNOTATION}{body}");
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", &source)]);
}

#[test]
fn a_setter_target_on_an_immutable_property_is_inapplicable_target_property_immutable() {
    assert_matches_kotlinc("@set:A val a = 1\nclass C { @setparam:A val b = 1 }\n");
}

#[test]
fn a_param_target_outside_a_primary_constructor_is_inapplicable_param_target() {
    assert_matches_kotlinc(
        "@param:A val a = 1\nfun f(@param:A x: Int) {}\nclass C { @param:A val b = 1 }\n",
    );
}

#[test]
fn a_property_target_on_a_declaration_that_is_not_a_property_is_inapplicable_target_on_property() {
    assert_matches_kotlinc(
        "@get:A class K\n@property:A fun f() {}\n@set:A fun g() {}\n\
         class C { @setparam:A fun h() {} }\nfun k() { @get:A val local = 1 }\n",
    );
}
