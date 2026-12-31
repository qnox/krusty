//! A delegated property's generated setter in an official Native dependency carries no
//! parameter name in KLIB IR; calling it from a consumer must still supply the value argument.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_delegated_property_setter_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyDelegatedPropertySetter.kt"),
        "DependencyDelegatedPropertySetter",
    );
}
