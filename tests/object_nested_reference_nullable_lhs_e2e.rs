//! A nested classifier named through an `object` is a static reference, so a `?` on its left-hand
//! side is invalid once `ProhibitCallableReferencesToStaticsWithTypeArgumentsOrNullMarkInLhs` is on.

use super::common;

#[test]
fn a_nullable_object_qualifier_of_a_nested_constructor_reference_is_rejected() {
    // kotlinc takes the enabled feature from its argument and krusty from this directive.
    let source = "// LANGUAGE: +ProhibitCallableReferencesToStaticsWithTypeArgumentsOrNullMarkInLhs
object Obj {
    class Nested
}

fun test() {
    Obj?::Nested
}
";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", source)],
        &[
            "-XXLanguage:+ProhibitCallableReferencesToStaticsWithTypeArgumentsOrNullMarkInLhs"
                .to_string(),
        ],
    );
}
