//! An enum entry that leaves an abstract member of its enum unimplemented is rejected, and an
//! entry whose body or enum implements every member is accepted. The complete reports are compared
//! with kotlinc.

use super::common;

#[test]
fn an_entry_reports_the_abstract_members_it_leaves_open() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface I { fun f(); val p: Int }\n\
             interface G<T> { fun m(t: T): List<T>; val v: T }\n\
             enum class E1 : I { X, Y { override fun f() {}; override val p = 1 } }\n\
             enum class E2 { A, B { override fun h() {} }; abstract fun h() }\n\
             enum class E3 : I {\n    X;\n    override fun f() {}\n}\n\
             enum class E4 { X { }, Y; abstract val q: Int; abstract fun r() }\n\
             class O { enum class P : I { X } }\n\
             class Outer { class Inner { enum class Deep : I { Y } } }\n\
             enum class A : G<String> { X }\n\
             enum class ABody : G<String> { X { } }\n\
             enum class B : Comparator<Int> { X }\n\
             enum class L : (Int) -> String { X }\n\
             enum class SuperCall : I {\n\
                 X { override fun f() = super.f(); override val p = 1 }\n\
             }\n\
             enum class UnmatchedOverride : G<String> {\n\
                 X { override fun m(t: Int) = listOf(t); override val v = \"\" }\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn entries_implementing_every_member_are_accepted() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/enumEntriesImplementAbstractMembers.kt"),
        "enum_entries_implement_abstract_members",
    );
}
