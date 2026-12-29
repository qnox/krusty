//! What a function's lowering notes about its SSA values, and what the finished function settles
//! from it.
//!
//! Whether a fact holds at a use depends on every path that reaches it, and the lowering is still
//! emitting some of those paths when it emits the use. The notes are therefore settled once the
//! function is complete.

use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::flowgraph::ControlFlowGraph;
use cranelift_codegen::ir::Function;

use super::*;

mod dominated_null_checks;
mod held_scalars;

/// The notes of one function.
#[derive(Default)]
pub(super) struct ValueFacts {
    pub(super) null_checks: dominated_null_checks::NullChecks,
    held_scalars: held_scalars::HeldScalars,
}

impl ValueFacts {
    /// Settle every note in the finished `function`.
    pub(super) fn settle(self, function: &mut Function) {
        self.null_checks.drop_dominated(function);
        self.held_scalars.compare_by_value(function);
    }
}
