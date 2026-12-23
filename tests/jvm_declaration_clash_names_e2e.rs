//! Two declarations that share a JVM signature are `CONFLICTING_JVM_DECLARATIONS`: with diagnostic
//! names rendered, krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn top_level_functions_with_one_jvm_signature_conflict() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "fun f(list: List<String>) {}\nfun f(list: List<Int>) {}\n",
    )]);
}

#[test]
fn a_member_taking_an_inherited_methods_erasure_is_an_accidental_override() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class Base {\n    fun take(values: List<String>) {}\n}\n\
         class Derived : Base() {\n    fun take(values: List<Int>) {}\n}\n",
    )]);
}

#[test]
fn two_inherited_declarations_with_one_erasure_are_a_conflicting_inherited_declaration() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface Strings<T> {\n    fun take(values: List<T>) {}\n}\n\
         interface Numbers<T> {\n    fun take(values: List<T>) {}\n}\n\
         class Both : Strings<String>, Numbers<Int>\n",
    )]);
}
