//! Modifiers one declaration writes together: an incompatible pair is `INCOMPATIBLE_MODIFIERS` on
//! both keywords and a keyword written twice is `REPEATED_MODIFIER`. With diagnostic names
//! rendered, krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn incompatible_visibility_and_inheritance_modifiers_are_reported_on_both_keywords() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "public private fun a() {}\n\
         final open class B\n\
         internal public val p = 1\n\
         abstract class C {\n    private open fun g() {}\n    final open fun h() {}\n    \
         private abstract fun j()\n    protected private val q = 1\n}\n",
    )]);
}

#[test]
fn a_repeated_modifier_is_reported_on_its_second_keyword() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "inline inline fun i() {}\nclass K(public public val y: Int)\n",
    )]);
}

#[test]
fn private_is_compatible_with_open_and_abstract_on_a_class_but_not_on_a_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "private open class P\nprivate abstract class Q\nclass K(private open val x: Int)\n\
         abstract class C { open abstract fun k() }\n",
    )]);
}
