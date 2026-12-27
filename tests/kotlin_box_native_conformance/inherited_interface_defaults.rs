//! A class a library inherits an interface default for answers a call named by the interface.

use super::run_native_against_official_producer;

/// A library class inherits the stdlib default of `Element.get` and another inherits the override
/// `ContinuationInterceptor` declares: the call through the element type reaches each class's own.
#[test]
fn native_official_library_class_inherits_an_interface_default_overridden_below() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyClassInheritsAnInterfaceDefaultOverriddenBelow.kt"
        ),
        "DependencyClassInheritsAnInterfaceDefaultOverriddenBelow",
    );
}
