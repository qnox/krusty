//! How an inlined lambda's frame opens and returns in kotlinc's `MethodInliner`.

use super::{jump_to_next, CodeBuilder, Emitter};
use krusty::ir::{Callee, IrDebugLocalProvenance, IrExpr, IrTypeOp};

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

    /// An inlined `return this` (`also`, `apply`): the block's value reads a local this block
    /// declared, and the block opened a spliced lambda frame. A read of an outer capture is the
    /// lambda's own value and stays inside the frame.
    pub(super) fn spliced_lambda_result_read(&self, stmts: &[u32], value: u32) -> bool {
        // A value-class receiver reads back through its `unbox-impl` cast or `box-impl` wrapper,
        // which writes no bytecode here, so the local under it is what the block returns.
        let IrExpr::GetValue(slot) = self.ir.expr(self.under_value_class_wrappers(value)) else {
            return false;
        };
        let Some(marker_pos) = stmts.iter().position(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        }) else {
            return false;
        };
        // Only temporaries declared ahead of the frame marker (such as `also`/`apply`'s saved
        // receiver) are outer returned receivers; body locals declared after it stay inside.
        stmts[..marker_pos].iter().any(|&statement| {
            matches!(
                self.ir.expr(statement),
                IrExpr::Variable { index, .. } if *index == *slot
            ) && !matches!(
                self.ir.debug_local_provenance(statement),
                Some(
                    krusty::ir::IrDebugLocalProvenance::InlineLambdaParameter { .. }
                        | krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { .. }
                )
            )
        })
    }

    /// Whether `expression` reads a local, possibly through a value-class representation change.
    pub(in crate::ir_emit) fn reads_local(&self, expression: u32) -> bool {
        matches!(
            self.ir.expr(self.under_value_class_wrappers(expression)),
            IrExpr::GetValue(_)
        )
    }

    pub(in crate::ir_emit) fn under_value_class_wrappers(&self, mut expression: u32) -> u32 {
        while let Some(operand) = self.value_class_wrapper_operand(expression) {
            expression = operand;
        }
        expression
    }

    /// The operand of a backend-inserted value-class `box-impl` or `unbox-impl` that carries no
    /// source line: a change of representation only, never a user's cast or call.
    pub(in crate::ir_emit) fn value_class_wrapper_operand(&self, wrapper: u32) -> Option<u32> {
        if self.ir.source_line(wrapper).is_some() {
            return None;
        }
        let IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } = self.ir.expr(wrapper)
        else {
            return None;
        };
        match (callee.as_ref(), dispatch_receiver) {
            (Callee::Static { name, .. }, None) if name == "box-impl" && args.len() == 1 => {
                Some(args[0])
            }
            (Callee::Virtual { name, .. }, Some(receiver))
                if name == "unbox-impl" && args.is_empty() =>
            {
                match self.ir.expr(*receiver) {
                    IrExpr::TypeOp {
                        op: IrTypeOp::Cast,
                        arg,
                        ..
                    } if self.ir.source_line(*receiver).is_none() => Some(*arg),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
