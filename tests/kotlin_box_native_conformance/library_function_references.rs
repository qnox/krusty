//! Function references a library body holds, which the official producer serializes in a rich or
//! an adapted form.

use super::run_native_against_official_producer;

/// A library body references the invocation its function-typed class inherits from the function
/// supertype.
#[test]
fn native_official_dependency_references_an_inherited_function_invocation_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/dependencyReferencesInheritedFunctionInvocation.kt"
        ),
        "dependencyReferencesInheritedFunctionInvocation",
    );
}

/// A library body holds function references that kotlinc adapts to their expected function type.
#[test]
fn native_official_dependency_adapted_function_references_run() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyAdaptedFunctionReferences.kt"),
        "DependencyAdaptedFunctionReferences",
    );
}

/// A library body returns and calls an unbound reference to an extension function.
#[test]
fn native_official_dependency_lowers_an_unbound_reference_to_an_extension_function() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyReferencesExtensionFunctionAsReflectiveType.kt"
        ),
        "DependencyReferencesExtensionFunctionAsReflectiveType",
    );
}

/// A library body adapts a reference bound to an extension function's receiver.
#[test]
fn native_official_dependency_bound_adapter_binds_the_extension_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyBoundAdapterOverExtensionReceiver.kt"
        ),
        "DependencyBoundAdapterOverExtensionReceiver",
    );
}
