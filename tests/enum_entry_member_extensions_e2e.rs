//! The members of an enum entry body see the member extensions that body declares.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/enumEntryMemberExtensions.kt");
const STEM: &str = "enumEntryMemberExtensions";

#[test]
fn an_entry_body_calls_its_member_extensions() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    for class in ["En", "En$E1", "En$E1$In"] {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

/// An enum member extension labelled like an entry is not that entry's body: the entry's own
/// extensions stay invisible to it.
#[test]
fn a_member_extension_named_like_an_entry_does_not_see_that_entry() {
    common::assert_errors_match_kotlinc(
        &[(
            "NamedLikeAnEntry.kt",
            "enum class En {\n    E1 {\n        val Int.only: Int get() = this\n    };\n\n    \
             fun Int.E1(): Int = this.only\n}\n",
        )],
        &[],
    );
}

/// An entry's extension stays unresolved outside that entry, including from an enum member
/// extension whose label is the entry's name.
#[test]
fn an_entry_extension_is_unresolved_outside_its_entry() {
    common::assert_errors_match_kotlinc(
        &[(
            "OutsideTheEntry.kt",
            "enum class En {\n    A { fun String.onlyA() = \"A\" + this },\n    B { fun g() = 1 };\n\n    \
             fun En.A() { \"x\".onlyA() }\n}\n",
        )],
        &[],
    );
}
