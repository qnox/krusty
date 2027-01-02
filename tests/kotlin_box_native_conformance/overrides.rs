//! Native override dispatch and member-extension var bridge regressions.

use super::{expect_native_klib_box, run_native_against_official_producer};

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// A library class's constructor takes a `Unit` value.
#[test]
fn native_official_dependency_constructor_with_a_unit_parameter_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/ConstructorWithUnitParameter.kt"),
        "ConstructorWithUnitParameter",
    );
}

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

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// An object literal and a local class extend a library class and override its members.
#[test]
fn native_official_dependency_local_class_extends_a_library_class_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/LocalClassExtendsDependencyClass.kt"),
        "LocalClassExtendsDependencyClass",
    );
}

/// A program class calls the implementation of an open library class's method through `super`.
#[test]
fn native_official_dependency_super_call_enters_the_library_class_method() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/SuperCallToLibraryClassMethod.kt"),
        "SuperCallToLibraryClassMethod",
    );
}
