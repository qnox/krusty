//! Native override dispatch and member-extension var bridge regressions.

use super::expect_native_klib_box;

#[test]
fn native_class_member_overriding_an_interface_member_dispatches_virtually() {
    let source = include_str!("../box_regressions/classMemberOverridesInterfaceMember.kt");
    expect_native_klib_box(source, "nativeClassMemberOverridesInterfaceMember");
}

#[test]
fn native_generic_member_extension_var_override_stores_the_unboxed_value() {
    let source = include_str!("../box_regressions/memberExtensionVarGenericOverride.kt");
    expect_native_klib_box(source, "nativeMemberExtensionVarGenericOverride");
}
