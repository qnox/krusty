use super::common;

#[test]
fn singleton_enclosing_receiver_and_nested_callables_match_kotlinc() {
    let source = include_str!("box_regressions/singletonEnclosingReceiver.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("SingletonEnclosingReceiver.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "SingletonEnclosingReceiver");
}
