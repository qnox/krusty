//! A supertype written twice in one list is reported at its second occurrence. The complete
//! reports are compared with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &[],
    );
}

#[test]
fn a_repeated_interface_is_reported_at_its_second_occurrence() {
    assert_matches_kotlinc(
        "interface I\n\
         interface J<T>\n\
         class A : I, I\n\
         class B : J<String>, I, J<String>\n\
         object O : I, I, I\n",
    );
}

#[test]
fn a_repeated_superclass_is_reported_at_its_second_occurrence() {
    assert_matches_kotlinc(
        "open class C\n\
         class D : C(), C()\n",
    );
}
