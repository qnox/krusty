//! The checked conversion from a declaration's result to its call-site substitution.
//!
//! A declaration that returns a type parameter yields a reference the call site reads at the
//! substituted type. Common lowering keeps that read as an explicit coercion, with the facts the
//! checker selected for it, and leaves what it costs to the target.

use super::{BodyLowering, FirLoweringFailure};
use crate::ir::{ExprId, IrExpr, IrTypeOp};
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

    /// The result `target` leaves before the call site reads it at its substituted type.
    pub(super) fn declared_call_result(
        &self,
        target: &crate::fir::FirCallTarget,
    ) -> Option<crate::fir::ResolvedTy> {
        match target {
            crate::fir::FirCallTarget::Module(target) => self
                .index
                .callable(super::expect_realization::realized_callable(
                    self.index, *target,
                ))
                .and_then(|callable| self.index.signature(callable.declaration))
                .map(|signature| signature.result),
            // Only a declaration that returns a bare type parameter hands the call an erased
            // reference to read at the substituted type. An expanded inline body leaves its
            // result at the call-site type: no erased slot remains.
            crate::fir::FirCallTarget::External {
                result,
                declared_result,
                inline,
                ..
            } => Some(
                declared_result
                    .filter(|declared| {
                        !inline.can_inline() && declared.get().non_null().is_ty_param()
                    })
                    .unwrap_or(*result),
            ),
            crate::fir::FirCallTarget::Intrinsic { result, .. }
            | crate::fir::FirCallTarget::Classifier { result, .. } => Some(*result),
            // The PHYSICAL result is what the emitted call leaves on the stack; a generic
            // supertype declaration returns its erasure, so the coercion to the logical result
            // has to be an explicit IR node.
            crate::fir::FirCallTarget::Super {
                physical_result, ..
            } => Some(*physical_result),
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
        // of the call: a suspension point's, which the declared result alone leaves the coroutine
        // ABI to cross, and a call that declares a type parameter, which a backend reads for how
        // the call's own erased result is kept. Keep that checked fact on the producer alongside
        // its declared result.
        if result == Ty::Unit {
            let producer = self.operand_bound_calls.get(&call).copied().unwrap_or(call);
            self.ir.set_logical_type(producer, result);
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

    /// A capture field keeps the type of the value it was constructed from, as kotlinc stores it;
    /// a read the checker typed at the narrower class its smart cast proved is cast to it.
    pub(super) fn capture_read_at_narrowed_type(&mut self, read: ExprId, narrowed: Ty) -> ExprId {
        let IrExpr::GetField { class, index, .. } = *self.ir.expr(read) else {
            return read;
        };
        let stored = self.ir.classes[class as usize].fields[index as usize].ty;
        self.narrow_stored_capture(read, stored, narrowed)
    }

    /// The same cast for a capture read through its constructor parameter, which a property
    /// initializer or an `init` block uses while the object is still being constructed.
    pub(super) fn constructor_capture_read_at_narrowed_type(
        &mut self,
        read: ExprId,
        owner: crate::fir::DeclarationId,
        field: u32,
        narrowed: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let class = self.storage_class(owner)?;
        let stored = self.ir.classes[class as usize]
            .ctor_args
            .get(field as usize)
            .map(|argument| argument.ty)
            .ok_or(FirLoweringFailure::InvalidConstructorCapture { owner, field })?;
        Ok(self.narrow_stored_capture(read, stored, narrowed))
    }

    fn narrow_stored_capture(&mut self, read: ExprId, stored: Ty, narrowed: Ty) -> ExprId {
        if !narrows_stored_capture(stored, narrowed) {
            return read;
        }
        self.ir.add_expr(
            IrExpr::type_op(IrTypeOp::smart_cast(narrowed), read, narrowed).with_flow_proven(true),
        )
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

/// Whether `narrowed` is a class narrower than the type a capture field stores.
fn narrows_stored_capture(stored: Ty, narrowed: Ty) -> bool {
    match (stored.non_null().kind(), narrowed.kind()) {
        // A class with type arguments stores its erased class, so only another class narrows it.
        (TyKind::Obj(stored_class, _), TyKind::Obj(narrowed_class, _)) => {
            !crate::types::same(stored_class, narrowed_class)
                && !matches!(stored.kind(), TyKind::PlatformNullable(_))
                && !narrowed.is_nullable()
        }
        _ => false,
    }
}
