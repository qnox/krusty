//! A SAM constructor used as the argument of a generic call in a function whose return type is
//! inferred: the lambda is typed from the parameter it fills (`Comparator<in String>`), so the
//! signature pass and the body check agree and the class matches kotlinc byte for byte.

use super::common;

#[test]
fn sam_constructor_argument_in_an_inferred_return_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "SamCtorArgument",
        "fun byLength(l: List<String>) = l.sortedWith(Comparator { a, b -> a.length - b.length })\n\
         fun byText(l: List<String>) = l.sortedWith(Comparator { a, b -> a.compareTo(b) })\n",
        &["SamCtorArgumentKt"],
    );
}
