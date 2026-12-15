use super::common;

#[test]
fn retained_default_and_inline_side_tables_match_kotlinc() {
    let source = include_str!("box_regressions/retainedSyntaxSideTables.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("RetainedSyntaxSideTables.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "RetainedSyntaxSideTables");
}
