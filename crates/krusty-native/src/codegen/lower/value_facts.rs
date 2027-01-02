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

mod boxed_locals;
mod held_scalars;

/// The notes of one function.
#[derive(Default)]
pub(super) struct ValueFacts {
    held_scalars: held_scalars::HeldScalars,
    boxed_locals: boxed_locals::BoxedLocals,
}

impl ValueFacts {
    /// Settle every note in the finished `function`.
    pub(super) fn settle(self, function: &mut Function) {
        if self.held_scalars.is_empty() && self.boxed_locals.is_empty() {
            return;
        }
        let cfg = ControlFlowGraph::with_function(function);
        let dominators = DominatorTree::with_function(function, &cfg);
        self.held_scalars
            .compare_by_value(function, &cfg, &dominators);
        self.boxed_locals.compare_by_value(function, &dominators);
    }
}
