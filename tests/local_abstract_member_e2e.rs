//! A local or anonymous class must implement the abstract members its supertypes leave open, and
//! the members an inherited body-local class or a member extension overrides count. The complete
//! reports are compared with kotlinc.

use super::common;

#[test]
fn local_and_anonymous_classes_leave_members_open() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface I { fun f(): String; val p: Int }\n\
             fun use() {\n\
             \x20   val o = object : I {\n\
             \x20       override fun f() = \"x\"\n\
             \x20   }\n\
             \x20   class L : I {\n\
             \x20       override val p = 1\n\
             \x20   }\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn local_and_anonymous_classes_leave_dependency_interface_members_open() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "fun use() {\n\
             \x20   class E1 : Comparable<String>\n\
             \x20   val o1 = object : Comparable<String> {}\n\
             \x20   val o2 = object : Iterable<Int> {}\n\
             \x20   val o3 = object : Iterator<String> {}\n\
             \x20   class E2 : Runnable\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn local_classes_that_inherit_or_extend_owe_nothing() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/localClassesImplementInheritedMembers.kt"),
        "local_abstract_member_owes_nothing",
    );
}
