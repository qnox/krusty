//! Expansion of an inline function's common-IR body where it is called.
//!
//! A call of an inline function is expanded by copying the function's lowered body into the call
//! site: the copy is specialized to the call's type arguments, its values are renumbered into the
//! caller's, and its returns leave a frame the expansion builds around it. Checked source calls and
//! calls in serialized dependency bodies both expand through these operations.

mod body_splice;
mod enclosure;
mod escaping_lambda;
mod lambda_template;
mod result_frame;
mod specialization;
mod value_numbering;

pub(crate) use body_splice::{
    fresh_value_base, splice_inline_body, spliced_continuation_binding, InlineBodySplice,
    InlineBodySpliceFailure, InlineOperand, SplicedResult,
};
pub(crate) use enclosure::default_enclosure;
pub(crate) use escaping_lambda::{
    apply as apply_escaping_lambda_plan, expression_facts_use_binding, node_uses_binding,
    plan as plan_escaping_lambdas, specialize_dependency_lambdas, EscapingInlineTemplate,
    EscapingLambdaCaller,
};
pub(crate) use lambda_template::{prepare_inline_template, reachable_checked_returns};
pub(crate) use result_frame::{
    frame_exit, leaves_inline_frame, produce_sole_tail_return, record_returned_result_end,
    InlineReturn,
};
pub(crate) use specialization::{
    intrinsic_type_operand, specialize_inline_copy, type_operation_reifies,
};
pub(crate) use value_numbering::{
    mark_subtree, rebase_values, rehome_inline_body_values, value_indices,
};
