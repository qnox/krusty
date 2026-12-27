use super::common;

/// Constructor inference takes the result of every postponed generic producer, as a function call
/// does: two producers on one variable join, and an expected type that fixes the variable
/// (`Req<*, String>`, a nested `listOf`) types the producer against it.
#[test]
fn a_constructor_takes_every_postponed_producer_into_its_inference() {
    let source = include_str!("box_regressions/constructorReentersAfterPostponedProducers.kt");
    common::expect_box_same_as_kotlinc(source, "constructor_reenters_after_postponed_producers");
}
