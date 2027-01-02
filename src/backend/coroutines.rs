//! Target-neutral coroutine lowering: the normalizations every suspend-function lowering runs before
//! it splits a body at its suspension points.
//!
//! Common lowering keeps a `suspend fun` plain and records it in `IrFile::suspend_funs`. A target's
//! coroutine pass then realizes suspension. Whatever machine it builds, it first needs every
//! suspension point at a statement boundary, as a direct statement, a local's initializer, or an
//! assignment's value. The passes here do that rewrite on common IR:
//!
//! * [`suspension_points`] decides which expressions suspend;
//! * [`block_splicing`], [`statement_normalization`], [`value_try`] and [`value_when`] move a
//!   suspension out of a value-position block, `try` or `when` into statements of their own;
//! * [`hoisting`] lifts a suspension nested in an operand into a preceding temporary, in source
//!   evaluation order.
//!
//! [`continuation_parameters`] is the first step of the coroutine lowering itself, for the targets
//! that realize it on common IR rather than in their own pass (the JVM keeps its own).
//!
//! They preserve checked Kotlin meaning and choose no representation. A temporary takes the type
//! recorded for the value it holds, never one these passes derive; the constant a fresh temporary
//! starts from is the target's, asked through [`CoroutineRepresentation`].

mod block_splicing;
mod bottom_completion;
mod class_storage;
mod continuation_parameters;
mod control_flow;
mod coroutine_context;
mod entry_launcher;
mod hoisting;
mod label_reentry;
mod machine_normalization;
mod state_machine;
mod statement_normalization;
mod suspending_handlers;
mod suspension_points;
mod value_namespace;
mod value_try;
mod value_when;

pub use block_splicing::{diverging_control_core, splice_return_blocks};
pub use bottom_completion::{suspension_completion, unwrap_suspend_cast, SuspensionCompletion};
pub use continuation_parameters::{add_continuation_parameters, ContinuationDecline};
pub use control_flow::{expr_contains_owned_loop_jump, expr_has_return, stmt_diverges};
pub(crate) use entry_launcher::launch_suspend_entry;
pub use hoisting::{hoist_spliced_inline_bodies, hoist_suspensions};
pub use label_reentry::{split_at_suspensions, MachineStorage, ReentryDecline};
pub use statement_normalization::{
    normalize_block_inits, normalize_statement_try_results, split_unit_conditional_returns,
};
pub use suspending_handlers::desugar_suspending_handlers;
pub use suspension_points::{
    count_suspensions, expr_calls_suspend, is_suspension_point, recorded_suspension_result,
    suspend_call_fid, value_class_suspension_result,
};
pub use value_namespace::{function_value_types, is_rematerialized_null, max_value_index};
pub use value_try::desugar_value_try;
pub use value_when::desugar_value_when;

/// The private normalization entry for compiler-owned checked-source integration controls.
#[cfg(test)]
pub(crate) fn normalize_value_when_for_test(
    ir: &mut crate::ir::IrFile,
    expression: crate::ir::ExprId,
) -> Option<crate::ir::ExprId> {
    value_when::normalize_value_when(ir, expression)
}

pub use crate::ir::IrConst;
use crate::types::Ty;

/// The representation facts a target supplies to the shared suspend normalizations.
pub trait CoroutineRepresentation {
    /// Initialize a temporary before its branch assignment when its storage needs an explicit
    /// value. Continuation fields already have their storage default.
    fn temporary_initializer(&self, ty: &Ty) -> Option<IrConst>;

    /// Whether the target can split a value conditional directly in a local initializer when each
    /// suspending branch is already a single suspension point.
    fn keeps_direct_suspending_initializer(&self) -> bool {
        true
    }

    /// The type of a temporary in the caller that holds a same-file suspend call's result, given
    /// the callee's `declared` result and the callee's own type parameters, which the caller does
    /// not declare. A target that stores the value as the callee declares it keeps `declared`.
    fn suspension_result(&self, declared: Ty, callee_formals: &[crate::ir::IrTypeParameter]) -> Ty {
        let _ = callee_formals;
        declared
    }
}

/// What hoisting needs to type the temporaries it introduces.
pub struct SuspensionTyping<'a> {
    /// Every function's declared (pre-CPS) result, indexed by `FunId`.
    pub orig_rets: &'a [Ty],
    pub representation: &'a dyn CoroutineRepresentation,
}
