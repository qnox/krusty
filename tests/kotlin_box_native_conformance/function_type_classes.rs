//! Classes a library declares that implement a function type, which a function value reaches.

use super::run_native_against_official_producer;

/// A library class implements a function type and a library body invokes an instance as a
/// function value.
#[test]
fn native_official_dependency_invokes_a_class_implementing_a_function_type() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/dependencyClassImplementingFunctionTypeInvokedAsValue.kt"),
        "dependencyClassImplementingFunctionTypeInvokedAsValue",
    );
}

/// A library class inherits the invocation of a function type from its superclass.
#[test]
fn native_official_dependency_invokes_a_class_inheriting_a_function_types_invocation() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/dependencyClassInheritsFunctionTypeInvoke.kt"),
        "dependencyClassInheritsFunctionTypeInvoke",
    );
}

/// A library class private to its file implements a function type.
#[test]
fn native_official_dependency_invokes_a_private_class_implementing_a_function_type() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/dependencyPrivateClassImplementingFunctionType.kt"
        ),
        "dependencyPrivateClassImplementingFunctionType",
    );
}

/// A library object literal implements a function type.
#[test]
fn native_official_dependency_invokes_an_object_literal_implementing_a_function_type() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/dependencyObjectLiteralImplementingFunctionType.kt"
        ),
        "dependencyObjectLiteralImplementingFunctionType",
    );
}

/// A library class implements a suspend function type.
#[test]
fn native_official_dependency_invokes_a_class_implementing_a_suspend_function_type() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/dependencySuspendClassImplementingFunctionType.kt"
        ),
        "dependencySuspendClassImplementingFunctionType",
    );
}

/// A library body adapts a function value's `invoke` reference to a `Unit`-returning function type.
#[test]
fn native_official_dependency_adapts_a_function_value_invoke() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyAdaptsAFunctionValueInvoke.kt"),
        "DependencyBodyAdaptsAFunctionValueInvoke",
    );
}
