//! An `override` that matches nothing is `NOTHING_TO_OVERRIDE` and one of a final member is
//! `OVERRIDING_FINAL_MEMBER`: with diagnostic names rendered, krusty prints kotlinc's complete
//! errors, name, message and position.

use super::common;

#[test]
fn an_override_of_nothing_is_nothing_to_override() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { open fun f() {} }\nclass B : A() {\n    override fun g() {}\n}\n",
    )]);
}

#[test]
fn an_override_with_a_candidate_lists_it() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { open fun f(x: Int) {} }\nclass B : A() {\n    override fun f(x: String) {}\n}\n",
    )]);
}

#[test]
fn an_override_of_a_final_property_is_overriding_final_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { val p: Int = 1 }\nclass B : A() {\n    override val p: Int = 2\n}\n",
    )]);
}

#[test]
fn an_override_of_an_implicitly_final_function_is_overriding_final_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { fun f() {} }\nclass B : A() {\n    override fun f() {}\n}\n",
    )]);
}

#[test]
fn an_override_of_a_final_override_function_is_overriding_final_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "open class A { open fun f() {} }\nopen class B : A() { final override fun f() {} }\nclass C : B() {\n    override fun f() {}\n}\n",
    )]);
}
