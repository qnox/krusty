use super::common;

#[test]
fn unnamed_initializers_drop_init_prefix_only_for_nested_lifted_callables() {
    let source = include_str!("box_regressions/unnamedInitializerLiftedNames.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("UnnamedInitializerLiftedNames.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "UnnamedInitializerLiftedNames");
}
