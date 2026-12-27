//! A library suspend function whose `try` yields a `when` that suspends in some arm, run against
//! the official Native producer.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_suspends_in_a_value_when_inside_try() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodySuspendsInAValueWhenInsideTry.kt"),
        "DependencyBodySuspendsInAValueWhenInsideTry",
    );
}
