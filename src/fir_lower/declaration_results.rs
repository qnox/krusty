//! The checked conversion from a declaration's result to its call-site substitution.
//!
//! A declaration that returns a type parameter yields a reference the call site reads at the
//! substituted type. Common lowering keeps that read as an explicit coercion, with the facts the
//! checker selected for it, and leaves what it costs to the target.

use super::BodyLowering;
use crate::ir::{Callee, ExprId, IrExpr, IrTypeOp, IrVirtualTarget};
use crate::types::{Ty, TyKind};

impl BodyLowering<'_> {
    /// Record on a declaration-result coercion to an intersection the single type the checker
    /// selected for it (`FirTypeSubstitution::reified_runtime`): the type a platform that casts
    /// the read checks it at, as it erases the intersection.
    pub(super) fn record_intersection_read(
        &mut self,
        coercion: ExprId,
        call: &crate::fir::FirCall,
        ty: Ty,
    ) {
        if !self.ir.declaration_result_coercions.contains(&coercion)
            || !matches!(ty.non_null().kind(), TyKind::Intersection(_))
        {
            return;
        }
        let Some(erasure) = call
            .substitutions
            .iter()
            .find(|substitution| substitution.value.get().non_null() == ty.non_null())
            .map(|substitution| substitution.reified_runtime.get())
        else {
            return;
        };
        if let IrExpr::TypeOp { erased, .. } = &mut self.ir.exprs[coercion as usize] {
            *erased = Some(erasure);
        }
    }

    /// Preserve the checked semantic conversion from a declaration's result to its call-site
    /// substitution. Whether that conversion crosses a physical ABI boundary is target-owned; the
    /// JVM records its answer after generic erasure.
    pub(super) fn declaration_result(
        &mut self,
        call: ExprId,
        declared: Option<Ty>,
        result: Ty,
        source_line: u32,
    ) -> ExprId {
        if declared.is_none_or(|declared| declared == result) {
            return call;
        }
        // A Unit consumer can discard the result coercion and still needs the selected result
        // of a suspension point. Keep that checked fact on the producer alongside its declared
        // result, which still determines how the call crosses the coroutine ABI.
        if result == Ty::Unit {
            let producer = self.operand_bound_calls.get(&call).copied().unwrap_or(call);
            if self.ir.suspend_calls.contains_key(&producer) {
                self.ir.set_logical_type(producer, result);
            }
        }
        // The conversion remains the same checked source operation. Keep its position on the
        // original producer and on the selected call inside an operand-evaluation block.
        if source_line != 0 {
            self.ir.set_source_line_if_absent(call, source_line);
            if let Some(&selected) = self.operand_bound_calls.get(&call) {
                self.ir.set_source_line_if_absent(selected, source_line);
            }
        }
        self.record_declared_property_read(call, declared);
        // A suspension point's result is resumed by the state machine, which peels its own result
        // wrappers: no `Number` read applies to it.
        let producer = self.operand_bound_calls.get(&call).copied().unwrap_or(call);
        let suspends = self.ir.suspend_calls.contains_key(&producer);
        let coercion = self.ir.add_expr(
            IrExpr::type_op(IrTypeOp::ImplicitCoercion, call, result)
                .with_leaves_number_read(suspends),
        );
        self.ir.declaration_result_coercions.insert(coercion);
        coercion
    }

    /// The call `request` selects, read at the type its declaration gives the call site. The member
    /// a delegating class generates answers with the type the class declares, which may be one of
    /// the class's own type parameters.
    pub(super) fn external_call_result(
        &mut self,
        request: super::source_calls::ExternalCallRequest<'_>,
    ) -> Option<ExprId> {
        let result = request.result.get();
        let call = self.external_call(request)?;
        let declared = self.forwarder_result(call);
        let read = self.declaration_result(call, declared, result, 0);
        self.ir.set_logical_type(read, result);
        Some(read)
    }

    /// The type a call of a delegating class's generated member leaves, `None` for another call.
    fn forwarder_result(&self, mut call: ExprId) -> Option<Ty> {
        while let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(call)
        {
            call = *value;
        }
        let IrExpr::Call { callee, .. } = self.ir.expr(call) else {
            return None;
        };
        match &**callee {
            Callee::Virtual {
                target: Some(IrVirtualTarget::DelegatedFunction { results, .. }),
                ..
            } => Some(results.declared),
            _ => None,
        }
    }

    /// The value a written cast takes from `lowered`: a property read without the coercion its
    /// smart cast gave it, when the checker planned the cast against the `declared` type.
    pub(super) fn declared_cast_operand(&self, lowered: ExprId, declared: Option<Ty>) -> ExprId {
        match self.ir.expr(lowered) {
            IrExpr::TypeOp { arg, .. }
                if declared.is_some()
                    && self.ir.declaration_result_coercions.contains(&lowered) =>
            {
                *arg
            }
            _ => lowered,
        }
    }

    /// A property read has no call to carry the declaration's result type, so the read carries
    /// it: the conversion beneath it depends on whether the declaration returns a type parameter,
    /// which the storage type a target gives the read cannot say.
    fn record_declared_property_read(&mut self, mut read: ExprId, declared: Option<Ty>) {
        let Some(declared) = declared else { return };
        while let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(read)
        {
            read = *value;
        }
        let is_read = match self.ir.expr(read) {
            IrExpr::GetField { .. } | IrExpr::PropertyRead { .. } => true,
            IrExpr::Checked(operation) => {
                matches!(
                    **operation,
                    crate::ir::IrCheckedOperation::PropertyRead { .. }
                )
            }
            _ => false,
        };
        if is_read {
            self.ir.call_declared_ret.insert(read, declared);
        }
        // The read itself has the declaration's result: the conversion above it narrows it.
        if matches!(
            self.ir.expr(read),
            IrExpr::Checked(operation)
                if matches!(**operation, crate::ir::IrCheckedOperation::PropertyRead { .. })
        ) {
            self.ir.set_logical_type_if_absent(read, declared);
        }
    }
}
