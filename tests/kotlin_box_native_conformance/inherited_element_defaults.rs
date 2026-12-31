//! A class that extends `AbstractCoroutineContextElement` answers a call named by `Element`.

use super::run_native_against_official_producer;

/// A library class and a class here extend `AbstractCoroutineContextElement`, which inherits the
/// default of `Element.get`: a call through the element type or through the class itself answers.
#[test]
fn native_official_class_inherits_an_element_default_through_an_abstract_element() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyClassInheritsElementGetThroughAbstractElement.kt"
        ),
        "DependencyClassInheritsElementGetThroughAbstractElement",
    );
}
