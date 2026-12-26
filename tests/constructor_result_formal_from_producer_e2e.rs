use super::common;

/// A constructor variable that only the result of a postponed generic producer can fix takes that
/// result, as the same call to a function does: `Mapped(values, identityFunction())` infers
/// `R = String` from the producer, not the declared bound `Any?`, and a producer passed where a
/// nested `listOf(ParametersRequest(params, idTransform()))` expects `ParametersRequest<*, R>`
/// is typed against the caller's own variable.
#[test]
fn a_constructor_variable_is_fixed_by_the_result_of_a_postponed_producer() {
    let source = include_str!("box_regressions/constructorResultFormalFromProducer.kt");
    common::expect_box_same_as_kotlinc(source, "constructor_result_formal_from_producer");
}
