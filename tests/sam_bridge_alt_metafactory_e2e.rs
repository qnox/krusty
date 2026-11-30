//! A lambda converted to a `fun interface` whose method overrides a generic parent's is bound
//! through `LambdaMetafactory.altMetafactory`: the interface is called through the parent too, so
//! the call site lists the parent's erased descriptor as a bridge, as kotlinc's does. A bridge
//! that would box or unbox against the interface method is not one the metafactory can adapt, and
//! stays with the class strategy.

use super::common;

const SOURCE: &str = include_str!("box_regressions/FunInterfaceOverGenericParentBridges.kt");

#[test]
fn a_fun_interface_over_a_generic_parent_binds_its_erased_bridges() {
    common::assert_classes_identical_to_kotlinc("SamBridges", SOURCE, &["SamBridgesKt"]);
}

#[test]
fn the_converted_lambdas_run() {
    common::expect_box_ok_with_stdlib(SOURCE, "SamBridgesRun");
}
