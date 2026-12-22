//! The result of a copied inline body the caller adapts after the body's frame closes.

use super::inline_coercion::PendingPreCloseCopiedResult;
use super::spliced_lambda_result_owner;
use crate::ir_emit::declaration_types::jvm_is_erased_top;
use crate::ir_emit::{ir_ty_to_jvm, CodeBuilder, Emitter, Ty};
use krusty::ir::IrExpr;

#[derive(Clone, Copy)]
pub(super) enum CopiedFrameResult {
    Unit,
    Invocation {
        invocation: u32,
        ret: Ty,
        adapts_before_lambda_close: bool,
    },
    /// A value that is a suspension point the transformer takes, whose erased result the copied
    /// body returns, narrowed to the value's type `ty` once the frame has returned.
    Suspension {
        value: u32,
        /// The point itself when statements of the copied body precede it; they run in the
        /// frame, and the point leaves its result erased.
        point_after_statements: Option<u32>,
        ty: Ty,
        caller_line: Option<u32>,
        /// An `Object` coercion consumes the body, which is returned as the point left it.
        object_consumer: bool,
    },
    /// A nested provider plan still owns the adaptation; the copied frame only delays it until
    /// its own locals have ended.
    ProviderInvocation {
        invocation: u32,
        ret: Ty,
        caller_line: u32,
    },
    /// A same-module copied body physically produces its declaration-erased result inside the
    /// frame; the caller narrows or unboxes it only after the frame's debug locals end. A spliced
    /// lambda's result converts to its invocation's type after the lambda's locals end the same
    /// way.
    Coercion {
        expression: u32,
        arg: u32,
        type_operand: Ty,
        physical_arg: Option<Ty>,
    },
}

impl CopiedFrameResult {
    pub(super) fn is_provider(self) -> bool {
        matches!(self, Self::ProviderInvocation { .. })
    }
}

#[derive(Clone, Copy)]
pub(super) enum CopiedFrameTail {
    Owned(u32),
    Provider(u32),
}

impl CopiedFrameTail {
    pub(super) fn expression(self) -> u32 {
        match self {
            Self::Owned(expression) | Self::Provider(expression) => expression,
        }
    }

    pub(super) fn is_owned(self) -> bool {
        matches!(self, Self::Owned(_))
    }
}

impl Emitter<'_> {
    /// A copied inline-function frame result the caller physically adapts after the frame's
    /// locals end. Common IR marks the exact same-module result boundary; a nested same-module or
    /// provider-planned external boundary owns its own trailing result instead.
    pub(super) fn copied_frame_result(&self, block: u32, value: u32) -> Option<CopiedFrameResult> {
        // A safe call whose selector opens a spliced lambda frame joins that selector with its
        // null arm after the copied frame's closing nop. kotlinc narrows an erased invocation
        // before that nop. Unit materialization and other copied results still follow their
        // ordinary after-frame path.
        let adapts_before_lambda_close = self.active_safe_call_selector_contains(block)
            && self.trailing_value_opens_spliced_lambda_frame(value);
        // The copied body returns a suspension point's erased result as its declaration does:
        // kotlinc's template coerces it to the declaration's erased result, and the caller
        // narrows it to the call site's type once the frame has returned.
        let suspension = (self.ir.is_inline_result_boundary(block)
            && self.erases_copied_frame_result(block))
        .then(|| self.copied_frame_suspension_point(value))
        .flatten();
        if let Some(point) = suspension {
            let caller_line = self
                .is_declared_initializer_frame(block)
                .then(|| {
                    self.ir
                        .inline_copy_provenance(value)
                        .and_then(|provenance| provenance.last()?.call_line)
                })
                .flatten();
            return Some(CopiedFrameResult::Suspension {
                value,
                point_after_statements: point,
                ty: self.value_ty(value),
                caller_line,
                object_consumer: self.erased_results.contains(&block),
            });
        }
        let tail = self.copied_frame_tail(block, value)?;
        let expression = tail.expression();
        match *self.ir.expr(expression) {
            IrExpr::UnitInstance if tail.is_owned() => Some(CopiedFrameResult::Unit),
            IrExpr::InvokeFunction { ret, .. }
                if tail.is_owned()
                    && self.erases_copied_frame_result(block)
                    && self
                        .ir
                        .invocation_result_adaptation_line(expression)
                        .is_none()
                    && !matches!(ret, Ty::Unit | Ty::Nothing)
                    && self.transformed_result(expression).is_none()
                    && !self.erased_results.contains(&expression) =>
            {
                Some(CopiedFrameResult::Invocation {
                    invocation: expression,
                    ret,
                    adapts_before_lambda_close,
                })
            }
            IrExpr::InvokeFunction { ret, .. }
                if !tail.is_owned()
                    && self
                        .ir
                        .invocation_result_adaptation_line(expression)
                        .is_some()
                    && !matches!(ret, Ty::Unit | Ty::Nothing)
                    && self.transformed_result(expression).is_none()
                    && !self.erased_results.contains(&expression) =>
            {
                let caller_line = self
                    .ir
                    .inline_copy_provenance(expression)?
                    .last()?
                    .call_line?;
                Some(CopiedFrameResult::ProviderInvocation {
                    invocation: expression,
                    ret,
                    caller_line,
                })
            }
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if tail.is_owned()
                && self.erases_copied_frame_result(block)
                && self.transformed_result(expression).is_none() =>
            {
                Some(CopiedFrameResult::Coercion {
                    expression,
                    arg,
                    type_operand,
                    physical_arg: None,
                })
            }
            _ => None,
        }
    }

    /// A spliced lambda's result converted to the type its inline function expects of it. kotlinc
    /// inlines the lambda body as a method of its own: the body, and its locals, end at the
    /// lambda's own result, and the conversion to the invocation's type (boxing `parse(it)` for
    /// `let`'s `R`) follows those locals, before the inline function's line returns.
    pub(super) fn spliced_lambda_result_conversion(
        &self,
        stmts: &[u32],
        value: u32,
    ) -> Option<CopiedFrameResult> {
        if !self.opens_spliced_lambda_frame(stmts) {
            return None;
        }
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(value)
        else {
            return None;
        };
        // An enclosing copied frame whose tail reaches this conversion already owns its
        // adaptation.
        if self.inline_coercions.is_deferred(value) {
            return None;
        }
        // A lambda the result comes from owns the conversion: it precedes that lambda's own
        // return, inside its frame.
        if spliced_lambda_result_owner(self.ir, arg).is_some() {
            return None;
        }
        self.transformed_result(value)
            .is_none()
            .then_some(CopiedFrameResult::Coercion {
                expression: value,
                arg,
                type_operand,
                physical_arg: None,
            })
    }

    /// Follow only transparent trailing-value blocks inside one explicitly recorded copied result
    /// boundary. A nested copied boundary keeps ownership of its own result. A provider-planned
    /// external boundary keeps adaptation ownership too, but allows the enclosing copied frame to
    /// delay that adaptation until its own locals have ended.
    pub(super) fn copied_frame_tail(&self, block: u32, value: u32) -> Option<CopiedFrameTail> {
        if !self.ir.is_inline_result_boundary(block) {
            return None;
        }
        let mut tail = value;
        let mut provider_owned = false;
        while let IrExpr::Block {
            value: Some(inner), ..
        } = self.ir.expr(tail)
        {
            if self.ir.is_inline_result_boundary(tail) {
                return None;
            }
            provider_owned |= self.ir.external_inline_expansions.contains(&tail);
            tail = *inner;
        }
        Some(if provider_owned {
            CopiedFrameTail::Provider(tail)
        } else {
            CopiedFrameTail::Owned(tail)
        })
    }

    /// The suspension point a copied frame's value leaves erased: `Some(None)` when the value is
    /// the point, `Some(Some(inner))` when statements of the copied body run first, `inner` being
    /// the point or the nested copied frame that returns it erased as well.
    pub(in super::super) fn copied_frame_suspension_point(
        &self,
        value: u32,
    ) -> Option<Option<u32>> {
        if self.erased_suspension_point(value).is_some() {
            return Some(None);
        }
        let mut tail = value;
        loop {
            let IrExpr::Block {
                value: Some(inner), ..
            } = *self.ir.expr(tail)
            else {
                return None;
            };
            if self.transformed_result(tail).is_some() {
                return None;
            }
            if self.ir.is_inline_result_boundary(tail) {
                // A nested frame returns its own result: it counts when it leaves that result
                // erased too.
                return (self.erases_copied_frame_result(tail)
                    && self.copied_frame_suspension_point(inner).is_some())
                .then_some(Some(tail));
            }
            if self.erased_suspension_point(inner).is_some() {
                return Some(Some(inner));
            }
            tail = inner;
        }
    }

    pub(in super::super) fn erases_copied_frame_result(&self, block: u32) -> bool {
        self.ir.is_inline_suspend_result_frame(block)
            || self
                .ir
                .inline_declared_type(block)
                .is_some_and(|declared| jvm_is_erased_top(ir_ty_to_jvm(&declared)))
    }

    pub(super) fn emit_copied_frame_result_before_adaptation(
        &mut self,
        result: CopiedFrameResult,
        value: u32,
        code: &mut CodeBuilder,
    ) -> CopiedFrameResult {
        match result {
            CopiedFrameResult::Unit => {
                self.emit_discarding(value, code);
                result
            }
            CopiedFrameResult::Invocation {
                invocation,
                ret,
                adapts_before_lambda_close,
            } => {
                self.erased_results.insert(invocation);
                let enclosing = self.inline_coercions.pre_close.take();
                self.inline_coercions.pre_close = adapts_before_lambda_close
                    .then_some(PendingPreCloseCopiedResult { invocation, ret });
                self.emit_value(value, code);
                let unconsumed = self.inline_coercions.pre_close.take();
                self.inline_coercions.pre_close = enclosing;
                if unconsumed.is_some() && !code.is_dead() {
                    self.run.set_emit_error(
                        "a safe-call copied result did not reach its trailing lambda frame"
                            .to_string(),
                    );
                }
                result
            }
            CopiedFrameResult::ProviderInvocation { invocation, .. } => {
                self.erased_results.insert(invocation);
                self.emit_value(value, code);
                result
            }
            CopiedFrameResult::Suspension {
                value,
                point_after_statements: Some(point),
                ..
            } => {
                self.erased_results.insert(point);
                self.emit_value(value, code);
                self.erased_results.remove(&point);
                result
            }
            CopiedFrameResult::Suspension { value, .. } => {
                self.emit_erased_suspension(value, code);
                result
            }
            CopiedFrameResult::Coercion {
                expression,
                arg,
                type_operand,
                physical_arg: _,
            } => {
                if !self.inline_coercions.begin_deferred(expression) {
                    self.run.set_emit_error(
                        "a copied inline-result coercion recursively reused one expression"
                            .to_string(),
                    );
                    return result;
                }
                self.emit_value(value, code);
                let physical_arg = self.inline_coercions.finish_deferred(expression);
                if physical_arg.is_none() && !code.is_dead() {
                    self.run.set_emit_error(
                        "a copied inline-result coercion was not reached through its trailing value"
                            .to_string(),
                    );
                }
                CopiedFrameResult::Coercion {
                    expression,
                    arg,
                    type_operand,
                    physical_arg,
                }
            }
        }
    }

    pub(super) fn adapt_copied_frame_result(
        &mut self,
        result: CopiedFrameResult,
        code: &mut CodeBuilder,
    ) {
        match result {
            CopiedFrameResult::Unit => {
                if !code.is_dead() {
                    let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                    code.getstatic(unit, 1);
                }
            }
            CopiedFrameResult::Invocation {
                invocation,
                ret,
                adapts_before_lambda_close,
            } => {
                if adapts_before_lambda_close {
                    self.erased_results.remove(&invocation);
                    return;
                }
                if !self.erased_results.remove(&invocation) && !code.is_dead() {
                    self.narrow_invocation_result(ret, code);
                }
            }
            CopiedFrameResult::ProviderInvocation {
                invocation: _,
                ret,
                caller_line,
            } => {
                if !code.is_dead() {
                    // The enclosing copied boundary, rather than the provider expansion itself,
                    // now precedes the adaptation. Restore the containing same-file call line from
                    // its resolved copy provenance here. The provider's own recorded line names
                    // the inline declaration before this extra copied-frame boundary.
                    code.forget_line();
                    code.mark_line(caller_line);
                    self.narrow_invocation_result(ret, code);
                }
            }
            CopiedFrameResult::Suspension {
                object_consumer: true,
                ..
            } => {}
            CopiedFrameResult::Suspension {
                ty, caller_line, ..
            } => {
                if !code.is_dead() {
                    // The frame has returned: kotlinc resets the line and writes the caller's
                    // again at the instruction that narrows the erased result.
                    if let Some(line) = caller_line {
                        code.forget_line();
                        code.mark_line(line);
                    }
                    self.coerce_erased_suspension_result(ty, code);
                }
            }
            CopiedFrameResult::Coercion {
                expression: _,
                arg,
                type_operand,
                physical_arg,
            } => {
                if let Some(physical_arg) = physical_arg.filter(|_| !code.is_dead()) {
                    self.emit_deferred_inline_coercion(arg, type_operand, physical_arg, code);
                }
            }
        }
    }

    /// A provider result delayed through a copied same-file frame closes that containing frame on
    /// the copied declaration's mapped line while its marker locals are still open. The provider's
    /// caller-owned adaptation follows after those locals end.
    pub(super) fn close_provider_result_frame(
        &mut self,
        result: CopiedFrameResult,
        code: &mut CodeBuilder,
    ) {
        let CopiedFrameResult::ProviderInvocation { invocation, .. } = result else {
            return;
        };
        self.close_provider_invocation_frame(invocation, code);
    }

    pub(super) fn close_provider_invocation_frame(
        &mut self,
        invocation: u32,
        code: &mut CodeBuilder,
    ) {
        if code.is_dead() {
            return;
        }
        let line = self
            .ir
            .invocation_result_adaptation_line(invocation)
            .expect("a provider-owned result must retain its declaration line");
        code.forget_line();
        self.mark_expression_line(invocation, line, code);
        code.nop();
    }
}
