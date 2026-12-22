//! How an inlined lambda's frame opens and returns in kotlinc's `MethodInliner`.

use super::{jump_to_next, CodeBuilder, Emitter};
use krusty::ir::IrDebugLocalProvenance;

impl Emitter<'_> {
    /// kotlinc's `MethodInliner` stores an inlined lambda's arguments where the callee invokes it,
    /// and writes a `nop` for a line number to bind onto when there are none. `before` are the
    /// statements ahead of `statement` in the lambda's block, which binds each parameter, the
    /// receiver and the context parameters, so a lambda frame marker with none of them ahead is
    /// that parameterless case.
    pub(super) fn open_parameterless_lambda(
        &mut self,
        before: &[u32],
        statement: u32,
        code: &mut CodeBuilder,
    ) {
        if code.is_dead()
            || !matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        {
            return;
        }
        let binds_parameter = before.iter().any(|&bound| {
            matches!(
                self.ir.debug_local_provenance(bound),
                Some(
                    IrDebugLocalProvenance::InlineLambdaReceiver { .. }
                        | IrDebugLocalProvenance::InlineLambdaParameter { .. }
                        | IrDebugLocalProvenance::InlineLambdaContextParameter { .. }
                        | IrDebugLocalProvenance::InlineLambdaContinuation { .. }
                )
            )
        });
        if !binds_parameter {
            code.nop();
        }
    }

    /// kotlinc's inliner replaces the return of a lambda it inlines with `nop; goto end`
    /// (`MethodInliner.processReturns`), and the lambda's own locals (its parameters and frame
    /// marker) end at that `end`. Written here, before the frame's locals close; whether it was.
    pub(super) fn return_from_spliced_lambda(
        &mut self,
        stmts: &[u32],
        code: &mut CodeBuilder,
    ) -> bool {
        if code.is_dead() || !self.opens_spliced_lambda_frame(stmts) {
            return false;
        }
        code.nop();
        jump_to_next(code);
        true
    }
}
