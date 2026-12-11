//! A contract numbers its parameters with the value parameters first and the context parameters
//! after them.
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

const CALL_SITES: &str = include_str!("box_regressions/contextParameterContractCallSites.kt");

/// The same numbering at a call site: an effect about a value parameter narrows or initializes
/// the argument bound to it, not the context argument that happens to come first.
#[test]
fn contract_effects_at_a_call_site_follow_the_value_first_numbering() {
    common::expect_box_same_as_kotlinc(CALL_SITES, "ContextParameterContractCallSites");
}
