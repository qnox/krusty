//! Kotlin inherits nested classifiers along the superclass chain only. An interface's nested
//! classifier reaches neither an implementing class nor a sub-interface by its simple name, so a
//! same-named top-level classifier binds there instead, and two interfaces that each declare one
//! do not make the name ambiguous.

use super::common;

#[test]
fn sub_interface_and_implementing_class_do_not_see_an_interface_nested_classifier() {
    let result = common::compiler_diagnostics(
        &[(
            "Hidden.kt",
            "interface Outer {\n\
             \x20   class Nested\n\
             }\n\
             \n\
             interface Sub : Outer {\n\
             \x20   fun make(): Nested = Nested()\n\
             }\n\
             \n\
             abstract class Impl : Outer {\n\
             \x20   fun make(): Nested = Nested()\n\
             }\n",
        )],
        &[],
    );
    common::expect_identical_rejection(&result, "interface_nested_classifier_scope");
}
