//! An override with the wrong signature overrides nothing, and kotlinc also reports the abstract
//! member it left unimplemented. The complete reports are compared with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_class_with_a_mismatched_interface_override_leaves_the_member_unimplemented() {
    assert_matches_kotlinc(
        "interface I { fun f(x: Int) }\n\
         class A : I { override fun f(x: String) {} }\n\
         object O : I { override fun f(x: String) {} }\n",
    );
}

#[test]
fn a_class_with_a_mismatched_abstract_class_override_leaves_the_member_unimplemented() {
    assert_matches_kotlinc(
        "abstract class B { abstract fun g(x: Int) }\n\
         class C : B() { override fun g(x: String) {} }\n",
    );
}

#[test]
fn abstract_classes_and_interfaces_owe_nothing() {
    assert_matches_kotlinc(
        "interface I { fun f(x: Int) }\n\
         abstract class B { abstract fun g(x: Int) }\n\
         abstract class D : B() { override fun g(x: String) {} }\n\
         interface J : I { override fun f(x: String) {} }\n",
    );
}

#[test]
fn anonymous_and_local_classes_leave_the_member_unimplemented() {
    assert_matches_kotlinc(
        "interface I { fun f(x: Int) }\n\
         val v = object : I { override fun f(x: String) {} }\n\
         fun local() {\n\
         \x20   class L : I { override fun f(x: String) {} }\n\
         }\n",
    );
}

#[test]
fn a_companion_object_is_named_as_an_object() {
    assert_matches_kotlinc(
        "interface I { fun f(x: Int) }\n\
         class H { companion object : I { override fun f(x: String) {} } }\n\
         class N { companion object Named : I { override fun f(x: String) {} } }\n",
    );
}
