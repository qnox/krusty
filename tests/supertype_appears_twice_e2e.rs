//! A supertype written twice in one list is reported at its second occurrence. The complete
//! reports are compared with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_named_error_blocks_match_kotlinc(&[("Main.kt", source)]);
}

#[test]
fn a_repeated_interface_is_reported_at_its_second_occurrence() {
    assert_matches_kotlinc(
        "interface I\n\
         interface J<T>\n\
         typealias NI = I?\n\
         class A : I, I\n\
         class B : J<String>, I, J<String>\n\
         object O : I, I, I\n\
         class P : (Int) -> Int, Function1<Int, Int> { override fun invoke(p1: Int) = p1 }\n\
         enum class R : I, I { X }\n\
         class N : I, NI\n",
    );
}

#[test]
fn a_repeated_superclass_is_reported_at_its_second_occurrence() {
    assert_matches_kotlinc(
        "open class C\n\
         class D : C(), C()\n",
    );
}

#[test]
fn a_repeated_generic_supertype_with_different_arguments_is_reported() {
    // INCONSISTENT_TYPE_PARAMETER_VALUES is not yet reported on master, so assert krusty's complete
    // SUPERTYPE_APPEARS_TWICE diagnostics directly rather than comparing with kotlinc.
    let actual = common::krusty_error_blocks_with_args(
        &[(
            "Main.kt",
            "interface J<T>\n\
             class H : J<String>, J<Int>\n\
             class K : J<String>, J<String?>\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    assert_eq!(
        actual,
        vec![
            "Main.kt:2:22: [SUPERTYPE_APPEARS_TWICE] A supertype appears twice.".to_string(),
            "Main.kt:3:22: [SUPERTYPE_APPEARS_TWICE] A supertype appears twice.".to_string(),
        ]
    );
}
