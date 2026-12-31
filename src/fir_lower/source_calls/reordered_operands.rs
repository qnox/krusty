//! Which operands of a call reordered by its named arguments keep their place.

use super::super::BodyLowering;
use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrTypeOp};
use crate::types::{Ty, TyKind};

/// Where a call operand goes when the call neither keeps it in place nor passes it through
/// reordered temporary storage.
#[derive(Clone, Copy)]
pub(in super::super) enum OperandSpill {
    Call,
    Materialized,
}

/// Call-site ordering policy for passing an operand directly, spilling for argument reordering, or
/// staging eagerly.
#[derive(Clone, Copy)]
pub(in super::super) struct OperandPlacement {
    pub(in super::super) direct: bool,
    pub(in super::super) passable: bool,
    pub(in super::super) fallback: OperandSpill,
}

impl BodyLowering<'_> {
    /// Pass a call operand in place when `placement.direct` holds or a passable reordered operand
    /// has no side effect to move, spill it into reordered evaluation storage when passable, or
    /// stage it with `placement.fallback`.
    pub(in super::super) fn place_call_operand(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        placement: OperandPlacement,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        if placement.direct || (placement.passable && self.passes_reordered_operand_in_place(value))
        {
            self.direct_call_operand(value, parameter_ty)
        } else if placement.passable {
            self.spill_reordered_operand(value, parameter_ty, statements)
        } else {
            match placement.fallback {
                OperandSpill::Call => self.spill_call_operand(value, parameter_ty, statements),
                OperandSpill::Materialized => {
                    self.spill_materialized_operand(value, parameter_ty, statements)
                }
            }
        }
    }

    pub(in super::super) fn spill_call_operand(
        &mut self,
        value: ExprId,
        ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        let (declaration, temporary) = self.value_temporary(value, ty);
        self.ir.call_operand_bindings.insert(declaration);
        statements.push(declaration);
        let read = self.ir.add_expr(IrExpr::GetValue(temporary));
        // This read is generated while normalizing checked argument evaluation order, so it has no
        // source FIR node of its own. Preserve the already-specialized semantic operand type anyway:
        // a backend may need to distinguish `UInt` from its `int` carrier when the selected
        // declaration stores the value in an erased reference slot.
        self.ir.set_logical_type(read, ty);
        read
    }

    /// Preserve the checker-selected logical operand type on the allocation-free ordered path.
    /// Any representation-changing conversion is already explicit on the checked FIR receiver or
    /// argument and was lowered before this point. The consumer's selected parameter is already on
    /// the call node; writing it onto `value` would mutate the producer's semantic type (`Char - Int`
    /// consumed by `compareTo(Int)` must remain `Char`).
    pub(in super::super) fn direct_call_operand(&mut self, value: ExprId, _target: Ty) -> ExprId {
        value
    }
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
                    && self.ir.moves_unbound_callable_references_when_reordering()
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                // An unboxing / reference-to-primitive smart cast (`Any -> Double`, `Int? -> Int`,
                // `Any -> Nothing`) has a runtime cast or unbox and is spilled like `IrTypeOp::Cast`,
                // whereas widening (`Int -> Int?`, `String -> Any?`) keeps `arg`'s placement.
                let unboxes_or_narrows = self.ir.carried_type(*arg).is_some_and(|ty| {
                    ty.is_reference()
                        && (!type_operand.is_reference() || type_operand.non_null() == Ty::Nothing)
                });
                !unboxes_or_narrows && self.passes_reordered_operand_in_place(*arg)
            }
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyReference {
                    dispatch_receiver: None,
                    extension_receiver: None,
                    ..
                } = &**checked_op =>
            {
                self.ir.moves_unbound_callable_references_when_reordering()
            }
            IrExpr::GetValue(slot) => {
                self.stable_value_read(value).is_some()
                    || self.receiver_slots().any(|receiver| receiver == *slot)
            }
            _ => false,
        }
    }

    /// Store a reordered call's operand in a temporary of the type it evaluates to, as kotlinc's
    /// temporary holds it, and coerce it to the parameter where it is passed: a scalar or value
    /// class the parameter takes as a reference is boxed there, not before it is stored, a widened
    /// class keeps its static type, and a bound reference is held at its reflective type.
    pub(in super::super) fn spill_reordered_operand(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        self.spill_operand_binding(value, parameter_ty, true, statements)
    }

    /// Stage an operand whose call is materialized for an inline splicer or retained body rather
    /// than reordered by named arguments, keeping the declared parameter representation on the
    /// holder slot instead of narrowing reference slots to a concrete argument class.
    pub(in super::super) fn spill_materialized_operand(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        self.spill_operand_binding(value, parameter_ty, false, statements)
    }

    fn spill_operand_binding(
        &mut self,
        value: ExprId,
        parameter_ty: Ty,
        preserve_evaluated_class: bool,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        let first = statements.len();
        let read =
            self.spill_reordered_value(value, parameter_ty, preserve_evaluated_class, statements);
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
        preserve_evaluated_class: bool,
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
                let scalar_boxed = !operand_ty.is_reference()
                    && !matches!(operand_ty, Ty::Unit | Ty::Nothing | Ty::Error)
                    && type_operand.is_reference();
                // Keep concrete/value-class operands at their own static type in the temporary so
                // value classes stay unboxed until the call site, while excluding type parameters
                // (`reified T` smart casts must cast before storing).
                let class_widened = preserve_evaluated_class
                    && matches!(operand_ty.kind(), TyKind::Obj(..))
                    && operand_ty != type_operand
                    && type_operand.is_reference()
                    && !matches!(type_operand.kind(), TyKind::TyParam(..));
                if scalar_boxed || class_widened || self.is_reference_value(arg) {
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
        if preserve_evaluated_class {
            if let Some(operand_ty) = self.ir.carried_type(value) {
                if !operand_ty.is_reference()
                    && !matches!(operand_ty, Ty::Unit | Ty::Nothing | Ty::Error)
                    && parameter_ty.is_reference()
                {
                    let read = self.spill_call_operand(value, operand_ty, statements);
                    let read = self.reordered_operand_replay(value, read);
                    return self.ir.add_expr(IrExpr::type_op(
                        IrTypeOp::ImplicitCoercion,
                        read,
                        parameter_ty,
                    ));
                }
                if matches!(operand_ty.kind(), TyKind::Obj(..))
                    && operand_ty != parameter_ty
                    && parameter_ty.is_reference()
                {
                    let read = self.spill_call_operand(value, operand_ty, statements);
                    return self.reordered_operand_replay(value, read);
                }
            }
        }
        let read = self.spill_call_operand(value, parameter_ty, statements);
        self.reordered_operand_replay(value, read)
    }

    /// A temporary read physically replays this source operand in declaration-parameter order.
    /// Keep the operand's source line on that replay so the next direct operand can restore its own
    /// line, exactly as it would without the evaluation-order temporary. Keep its source origin too:
    /// kotlinc's read of the temporary spans the operand as written.
    fn reordered_operand_replay(&mut self, source: ExprId, replay: ExprId) -> ExprId {
        if let Some(origin) = self.ir.fir_origins.get(&source).cloned() {
            self.ir.fir_origins.insert(replay, origin);
        }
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

#[cfg(test)]
mod tests {
    use super::super::super::single_source_lowering::lower_single_source;
    use crate::ir::{Callee, IrConst, IrExpr, IrTypeOp};
    use crate::types::Ty;

    fn find_call_block(
        ir: &crate::ir::IrFile,
        callee_name: &str,
    ) -> (Vec<u32>, Option<u32>, Vec<u32>) {
        let target = ir
            .functions
            .iter()
            .position(|function| function.name == callee_name)
            .unwrap() as u32;
        ir.exprs
            .iter()
            .find_map(|expression| {
                let IrExpr::Block {
                    stmts,
                    value: Some(call),
                } = expression
                else {
                    return None;
                };
                match ir.expr(*call) {
                    IrExpr::Call {
                        callee,
                        dispatch_receiver,
                        args,
                    } if matches!(&**callee, Callee::Local { function, .. } if *function == target) => {
                        Some((stmts.clone(), *dispatch_receiver, args.clone()))
                    }
                    IrExpr::MethodCall {
                        class,
                        index,
                        receiver,
                        args,
                        ..
                    } if ir.classes[*class as usize].methods[*index as usize] == target => Some((
                        stmts.clone(),
                        Some(*receiver),
                        args.iter().map(|arg| arg.expect("present arg")).collect(),
                    )),
                    _ => None,
                }
            })
            .expect("call block")
    }

    #[test]
    fn reordered_non_effectful_receivers_stay_in_place() {
        let ir = lower_single_source(
            "fun Double.ext(a: Int, b: Long): String = \"${this}_${a}_${b}\"\n\
             fun mkLong(): Long = 2L\n\
             class Host {\n\
                 fun mem(a: Int, b: Long): String = \"${a}_${b}\"\n\
                 fun Double.memExt(a: Int, b: Long): String = \"${this}_${a}_${b}\"\n\
                 fun caller(param: Double): String {\n\
                     val local = 1.0\n\
                     this.mem(b = mkLong(), a = 1)\n\
                     param.memExt(b = mkLong(), a = 1)\n\
                     return local.ext(b = mkLong(), a = 1)\n\
                 }\n\
             }\n",
            "InPlaceReceivers",
        );

        let (mem_stmts, mem_dispatch, mem_args) = find_call_block(&ir, "mem");
        assert_eq!(
            mem_stmts.len(),
            1,
            "expected only the effectful named argument to spill: {mem_stmts:?}"
        );
        assert!(matches!(
            ir.expr(mem_dispatch.expect("dispatch receiver")),
            IrExpr::GetValue(0)
        ));
        assert!(matches!(
            ir.expr(mem_args[0]),
            IrExpr::Const(IrConst::Int(1))
        ));

        let (mem_ext_stmts, mem_ext_dispatch, mem_ext_args) = find_call_block(&ir, "memExt");
        assert_eq!(
            mem_ext_stmts.len(),
            1,
            "expected only the effectful named argument to spill: {mem_ext_stmts:?}"
        );
        assert!(matches!(
            ir.expr(mem_ext_dispatch.expect("dispatch receiver")),
            IrExpr::GetValue(0)
        ));
        assert!(matches!(ir.expr(mem_ext_args[0]), IrExpr::GetValue(1)));

        let (ext_stmts, ext_dispatch, ext_args) = find_call_block(&ir, "ext");
        assert_eq!(
            ext_stmts.len(),
            1,
            "expected only the effectful named argument to spill: {ext_stmts:?}"
        );
        assert!(ext_dispatch.is_none());
        assert!(matches!(ir.expr(ext_args[0]), IrExpr::GetValue(_)));
        assert!(matches!(
            ir.expr(ext_args[1]),
            IrExpr::Const(IrConst::Int(1))
        ));
    }

    #[test]
    fn reordered_effectful_and_scalar_receivers_spill_at_evaluated_type() {
        let ir = lower_single_source(
            "fun Int?.extNull(a: Int, b: Long): String = \"${this}_${a}_${b}\"\n\
             fun mkInt(): Int = 7\n\
             fun mkLong(): Long = 2L\n\
             fun caller(): String {\n\
                 var mutable = 5\n\
                 mutable.extNull(b = mkLong(), a = 1)\n\
                 return mkInt().extNull(b = mkLong(), a = 1)\n\
             }\n",
            "EffectfulReceivers",
        );

        let blocks: Vec<_> = ir
            .exprs
            .iter()
            .filter_map(|expression| {
                let IrExpr::Block {
                    stmts,
                    value: Some(call),
                } = expression
                else {
                    return None;
                };
                matches!(ir.expr(*call), IrExpr::Call { .. }).then_some((stmts.clone(), *call))
            })
            .collect();
        assert_eq!(blocks.len(), 2, "expected two reordered calls: {blocks:?}");
        for (stmts, call) in blocks {
            assert_eq!(stmts.len(), 2, "expected receiver + effectful arg spills");
            for stmt in &stmts {
                assert!(
                    ir.argument_evaluation_bindings.contains(stmt),
                    "expected argument_evaluation_binding on {stmt:?}"
                );
            }
            assert!(matches!(
                ir.expr(stmts[0]),
                IrExpr::Variable { ty: Ty::Int, .. }
            ));
            let IrExpr::Call { args, .. } = ir.expr(call) else {
                unreachable!();
            };
            assert!(matches!(
                ir.expr(args[0]),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    type_operand,
                    ..
                } if *type_operand == Ty::nullable(Ty::Int)
            ));
        }
    }

    #[test]
    fn reordered_primitive_smart_cast_receiver_spills_before_later_operands() {
        let ir = lower_single_source(
            "fun Double.ext(a: Int, b: Long): String = \"${this}_${a}_${b}\"\n\
             fun mkLong(): Long = 2L\n\
             fun caller(any: Any): String = if (any is Double) any.ext(b = mkLong(), a = 1) else \"no\"\n",
            "SmartCastReceiver",
        );

        let (stmts, _, _) = find_call_block(&ir, "ext");
        assert_eq!(
            stmts.len(),
            2,
            "expected smart-casted receiver + arg spills: {stmts:?}"
        );
        assert!(matches!(
            ir.expr(stmts[0]),
            IrExpr::Variable { ty: Ty::Double, .. }
        ));
    }
}
