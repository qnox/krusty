//! Which operands of a call reordered by its named arguments keep their place.

use super::super::BodyLowering;
use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrTypeOp};
use crate::kotlin_version::Quirk;
use crate::types::Ty;

impl BodyLowering<'_> {
    /// Whether a call whose named arguments reorder it passes `value` in place, as kotlinc does
    /// for an operand with no effect to reorder: a constant, a read of a `val`, a parameter or a
    /// receiver, a non-SAM function literal, or an unbound class literal. Kotlin 2.4 also moves
    /// plain unbound callable references. Effectful operands are stored in source order.
    pub(in super::super) fn passes_reordered_operand_in_place(&self, value: ExprId) -> bool {
        match self.ir.expr(value) {
            // A function literal's captures are reads of the enclosing body's locals and cells.
            IrExpr::Const(_)
            | IrExpr::KClassLiteral { value: None, .. }
            | IrExpr::Lambda { sam: None, .. } => true,
            IrExpr::CallableReference(reference) => {
                reference.bound_receiver.is_none()
                    && reference.bound_contexts == 0
                    && !reference.is_adapted()
                    && self
                        .ir
                        .reference
                        .has(Quirk::NamedArgumentsMoveUnboundCallableReferences)
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.passes_reordered_operand_in_place(*arg),
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyReference {
                    dispatch_receiver: None,
                    extension_receiver: None,
                    ..
                } = &**checked_op =>
            {
                self.ir
                    .reference
                    .has(Quirk::NamedArgumentsMoveUnboundCallableReferences)
            }
            IrExpr::GetValue(slot) => {
                self.stable_value_read(value).is_some()
                    || self.receiver_slots().any(|receiver| receiver == *slot)
            }
            _ => false,
        }
    }

    /// Store a reordered call's operand in a temporary of the type it evaluates to, as kotlinc's
    /// temporary holds it, and coerce it to the parameter where it is passed: a scalar the parameter
    /// takes as a reference is boxed there, not before it is stored, and a bound reference is held at
    /// its own reflective type (`KFunction0`, `KProperty0`).
    pub(in super::super) fn spill_reordered_operand(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        let first = statements.len();
        let read = self.spill_reordered_value(value, parameter_ty, statements);
        // These holders, and only these, are kotlinc's argument-order variables, which take their
        // slots before their values are evaluated. Any other call-operand holder is a staging of
        // the operand, stored once it is evaluated.
        for &declaration in &statements[first..] {
            self.ir.argument_evaluation_bindings.insert(declaration);
        }
        read
    }

    fn spill_reordered_value(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        if let &IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(value)
        {
            if let Some(operand_ty) = self.ir.logical_type(arg) {
                let boxed = !operand_ty.is_reference() && type_operand.is_reference();
                if boxed || self.is_reference_value(arg) {
                    let read = self.spill_call_operand(arg, operand_ty, statements);
                    let read = self.reordered_operand_replay(value, read);
                    return self.ir.add_expr(IrExpr::type_op(
                        IrTypeOp::ImplicitCoercion,
                        read,
                        type_operand,
                    ));
                }
            }
        }
        if self.is_reference_value(value) {
            if let Some(reference_ty) = self.ir.logical_type(value) {
                let read = self.spill_call_operand(value, reference_ty, statements);
                return self.reordered_operand_replay(value, read);
            }
        }
        let read = self.spill_call_operand(value, parameter_ty, statements);
        self.reordered_operand_replay(value, read)
    }

    /// A temporary read physically replays this source operand in declaration-parameter order.
    /// Keep the operand's source line on that replay so the next direct operand can restore its own
    /// line, exactly as it would without the evaluation-order temporary.
    fn reordered_operand_replay(&mut self, source: ExprId, replay: ExprId) -> ExprId {
        if let Some(line) = self.ir.source_line(source) {
            self.ir.set_source_line(replay, line);
        }
        replay
    }

    fn is_reference_value(&self, value: ExprId) -> bool {
        match self.ir.expr(value) {
            IrExpr::CallableReference(_) => true,
            IrExpr::Checked(checked_op) => {
                matches!(&**checked_op, IrCheckedOperation::PropertyReference { .. })
            }
            _ => false,
        }
    }
}
