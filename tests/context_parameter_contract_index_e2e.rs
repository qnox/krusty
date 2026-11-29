//! A contract refers to value parameters by index among the value parameters, which leave out the
//! declaration's context parameters.
//!
//! `context(any: Any) inline fun compute(block: ...)` records `block` as value parameter 1 in the
//! `Function.contract` of its metadata (0 is the receiver); krusty counted the context parameter
//! too and recorded 2.

use super::common;

const SOURCE: &str = include_str!("box_regressions/contextParameterContractIndex.kt");

#[test]
fn contract_parameter_index_leaves_out_context_parameters_as_kotlinc_does() {
    common::assert_class_matches_kotlinc("ContextParameterContractIndex", SOURCE, "Holder");
    common::assert_class_matches_kotlinc(
        "ContextParameterContractIndex",
        SOURCE,
        "ContextParameterContractIndexKt",
    );
    common::expect_box_same_as_kotlinc(SOURCE, "ContextParameterContractIndexRun");
}
