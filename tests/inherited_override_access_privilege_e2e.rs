//! A class that inherits one implementation of a function without overriding it is exactly as
//! visible as that implementation. kotlinc reports it at the class name when the implementation
//! is less visible than a declaration it implements (`CANNOT_WEAKEN_ACCESS_PRIVILEGE`), whatever
//! the class kind, and reports a member that an override declares at the override instead.

use super::common;

fn assert_accepted(source: &str) {
    common::assert_accepted_like_kotlinc(source);
}

fn assert_matches_kotlinc(source: &str) {
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", source)]);
}

#[test]
fn a_class_is_reported_for_a_less_visible_implementation_it_inherits() {
    assert_matches_kotlinc(
        "interface T { fun foo() }\n\
         interface T2 : T\n\
         open class C { protected fun foo() {} }\n\
         open class CO { protected open fun foo() {} }\n\
         open class CI { internal open fun foo() {} }\n\
         class E1 : C(), T\n\
         class E2 : CO(), T2\n\
         class E4 : CI(), T\n\
         abstract class E8 : CO(), T\n\
         val z: T = object : C(), T {}\n\
         fun loc() { class L : CO(), T; val o = object : CI(), T {} }\n",
    );
}

#[test]
fn an_inherited_property_is_compared_at_its_getter() {
    assert_matches_kotlinc(
        "interface T { val x: Int }\n\
         interface TV { var y: Int }\n\
         open class C { protected val x: Int = 1 }\n\
         open class CO { protected open val x: Int = 1 }\n\
         open class CI { internal open val x: Int = 1 }\n\
         open class CV { protected open var y: Int = 1 }\n\
         open class CS {\n\
         \x20   open var y: Int = 1\n\
         \x20       protected set\n\
         }\n\
         class E1 : C(), T\n\
         class E2 : CO(), T\n\
         class E3 : CI(), T\n\
         class E4 : CV(), TV\n\
         class E5 : CS(), TV\n\
         abstract class E6 : CO(), T\n\
         val z: T = object : CO(), T {}\n",
    );
}

#[test]
fn a_visible_or_overridden_implementation_is_accepted() {
    assert_accepted(
        "interface T { fun foo() }\n\
         open class CO { protected open fun foo() {} }\n\
         open class CP { open fun foo() {} }\n\
         open class Mid2 : CO(), T { public override fun foo() {} }\n\
         class F1 : CP(), T\n\
         class F3 : Mid2()\n\
         class F4 : CO(), T { override fun foo() {} }\n",
    );
}

#[test]
fn a_member_an_intermediate_class_re_abstracts_is_not_the_implementation() {
    assert_accepted(
        "open class C { protected open fun foo() {} ; protected open val p: Int = 1 }\n\
         abstract class D : C() { public abstract override fun foo(); public abstract override val p: Int }\n\
         abstract class E : D()\n",
    );
}

#[test]
fn only_the_class_that_declares_the_weaker_override_is_reported() {
    assert_matches_kotlinc(
        "interface T { fun foo() }\n\
         open class Mid : T { protected override fun foo() {} }\n\
         class F2 : Mid()\n",
    );
}

#[test]
fn a_substituted_declaration_is_compared_with_the_inherited_implementation() {
    assert_matches_kotlinc(
        "interface G<X> { fun get(x: X) }\n\
         open class GB { protected fun get(x: String) {} }\n\
         class H : GB(), G<String>\n",
    );
}
