//! WebAssembly override dispatch and member-extension var bridge regressions.

use super::expect_wasm_box;

#[test]
fn wasm_subclass_and_library_iterator_share_a_primitive_iterator_type() {
    expect_wasm_box(
        include_str!("box_regressions/classMemberOverridesInterfaceMember.kt"),
        "classMemberOverridesInterfaceMember",
    );
}

#[test]
fn wasm_generic_member_extension_var_override_stores_the_unboxed_value() {
    expect_wasm_box(
        include_str!("box_regressions/memberExtensionVarGenericOverride.kt"),
        "memberExtensionVarGenericOverride",
    );
}
