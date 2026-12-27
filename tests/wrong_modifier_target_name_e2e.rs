//! A modifier a declaration cannot carry is `WRONG_MODIFIER_TARGET`: with diagnostic names rendered,
//! krusty prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn a_modifier_on_a_declaration_it_does_not_apply_to_is_wrong_modifier_target() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "fun g() { enum class E { X } }\nclass K(inline val x: Int)\n",
    )]);
}

#[test]
fn a_modifier_on_a_top_level_callable_it_cannot_carry_is_wrong_modifier_target() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "protected fun f() {}\nprotected val a = 1\nprotected val b: Int get() = 1\n\
         protected val c by lazy { 1 }\noverride fun g() {}\n",
    )]);
}
