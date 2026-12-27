use super::common;

/// A local that cannot be called does not hide an outer extension-function value of the same
/// name: `designer.designer()` inside `fun patch(designer: Designer.() -> Unit)` with a local
/// `val designer = Designer()` resolves to the parameter, as kotlinc does.
#[test]
fn a_local_without_invoke_does_not_hide_an_outer_function_value() {
    let source = include_str!("box_regressions/nonInvokableLocalKeepsOuterCallable.kt");
    common::expect_box_same_as_kotlinc(source, "non_invokable_local_keeps_outer_callable");
}
