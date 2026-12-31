//! An `inner` class of an enum entry body reads the enum's own members and the entry's properties
//! wherever they are declared.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/enumEntryInnerClassScope.kt");
const STEM: &str = "enumEntryInnerClassScope";

#[test]
fn an_inner_class_of_an_entry_body_sees_the_enum_and_entry_members() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    for class in [
        "En",
        "En$E1",
        "En$E1$In",
        "En$E2",
        "En$E2$In",
        "En$E3",
        "En$E3$In",
        "En$E3$In$D",
        "En$E3$In$D$E",
    ] {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
