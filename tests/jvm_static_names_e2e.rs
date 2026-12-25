//! `@JvmStatic` on a function its host cannot make static: with diagnostic names rendered, krusty
//! prints kotlinc's complete errors, name, message and position.

use super::common;

#[test]
fn a_top_level_function_cannot_be_jvm_static() {
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", "@JvmStatic fun f() {}\n")]);
}

#[test]
fn a_member_of_an_ordinary_class_cannot_be_jvm_static() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class C {\n    @JvmStatic fun f() {}\n}\n",
    )]);
}

#[test]
fn a_non_public_member_of_an_interface_companion_cannot_be_jvm_static() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface I {\n    companion object {\n        @JvmStatic private fun f() {}\n    }\n}\n",
    )]);
}

#[test]
fn an_override_in_a_named_object_cannot_be_jvm_static() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface I {\n    fun f()\n}\nobject O : I {\n    @JvmStatic override fun f() {}\n}\n",
    )]);
}
