use super::common;

#[test]
fn delegated_member_extension_calls_dispatch_through_concrete_delegate() {
    let source = include_str!("box_regressions/delegatedMemberExtensionDispatch.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let classes =
        common::classes_against_kotlinc_module(&[("DelegatedMemberExtensionDispatch.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(&source, "DelegatedMemberExtensionDispatch");
}
