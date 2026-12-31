//! The runtime shapes Kotlin's `is` expands into, built once for every common-IR producer.
//!
//! Checked FIR lowering and KLIB body lowering both lower `is`. The test a nullable target takes,
//! and the IR every test produces, are chosen and built here, so the two cannot drift apart. Each
//! caller keeps only the facts it owns, such as reified targets or an erased upper bound.

use super::{ExprId, IrBinOp, IrBindingStability, IrConst, IrExpr, IrFile, IrTypeOp};
use crate::types::Ty;

/// The language-defined answer for an instance check that does not depend on the operand.
pub(crate) fn settled_instance_answer(target: Ty) -> Option<bool> {
    (target.non_null().canonical_semantic() == Ty::Nothing).then_some(false)
}

/// kotlin IR's `IrType.isNullable()`: a nullable or flexible occurrence, or a type parameter whose
/// bound admits `null`. A definitely-non-null `T & Any` does not.
pub(crate) fn admits_null_at_runtime(ty: Ty) -> bool {
    ty.admits_null() || (ty.is_ty_param() && ty.upper_bound_admits_null())
}

/// Where a tested operand is read from twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestedOperand {
    /// The operand is a stable read of this slot, tested in place.
    Stable(u32),
    /// The operand is evaluated once into this fresh temporary slot.
    Temporary(u32),
}

/// Checked facts governing how `value as? target` guards and binds its operand.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SafeCastShape {
    pub erased: Option<Ty>,
    pub same_erased_upper_bound: bool,
    pub reified_target: bool,
}

fn runtime_target_erases_to_any(runtime_target: Ty, erased: Option<Ty>) -> bool {
    let any = Some(crate::types::wk::any());
    runtime_target.non_null().obj_internal() == any
        || (runtime_target.is_ty_param()
            && erased.is_some_and(|erasure| erasure.non_null().obj_internal() == any))
}

impl IrFile {
    /// The slot a lowered `operand` reads, when it is a read of a stable binding.
    pub(crate) fn stable_value_read(&self, operand: ExprId) -> Option<u32> {
        match self.expr(operand) {
            IrExpr::GetValue(slot)
                if self.binding_read_stability.get(&operand)
                    == Some(&IrBindingStability::Stable) =>
            {
                Some(*slot)
            }
            _ => None,
        }
    }

    /// The expression whose value `expression` is: itself, or the operand of the implicit
    /// upcasts around it, which convert nothing (kotlinc inserts no cast for one).
    pub(crate) fn without_upcasts(&self, mut expression: ExprId) -> ExprId {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            upcast: true,
            ..
        } = self.expr(expression)
        {
            expression = *arg;
        }
        expression
    }

    /// `operand is target` (or `!is`). A target `Nothing` has no instances, but kotlinc does not
    /// fold the test: the operand is still tested, and each backend answers it from its own
    /// representation of the uninstantiable type.
    pub(crate) fn instance_check(&mut self, negated: bool, operand: ExprId, target: Ty) -> ExprId {
        let op = if negated {
            IrTypeOp::NotInstanceOf
        } else {
            IrTypeOp::InstanceOf
        };
        self.add_expr(IrExpr::type_op(op, operand, target))
    }

    /// `Unit` as the value of `effect`, for a consumer that needs a reference where `effect`
    /// leaves none, such as a type test of a call returning `Unit`. Returns the value read and the
    /// block that evaluates both.
    pub(crate) fn unit_after_effect(&mut self, effect: ExprId) -> (ExprId, ExprId) {
        let unit = self.add_expr(IrExpr::UnitInstance);
        let block = self.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(unit),
        });
        (unit, block)
    }

    /// `value as? target`, for a `value` of the checked type `operand_type`: one evaluation followed
    /// by an `is target` guard, a checked cast on the successful branch, and `null` otherwise.
    /// `IrTypeOp::SafeCast` cannot be a backend no-op: the guarded shape is language semantics, so
    /// it is built here for every common-IR producer. A stable read is tested and cast in place;
    /// any other operand is evaluated once into the temporary slot `temporary` allocates, which is
    /// asked for only then.
    pub(crate) fn safe_cast(
        &mut self,
        mut value: ExprId,
        operand_type: Ty,
        target: Ty,
        shape: SafeCastShape,
        temporary: impl FnOnce() -> u32,
    ) -> ExprId {
        // A safe cast to either `Nothing` or `Nothing?` can never produce a non-null value. Fold
        // the whole cast here, while the semantic target is still available: retaining the generic
        // guarded `when` would leave an unreachable cast branch whose JVM stack type (`Object`)
        // still has to verify against the null-only result branch. The operand remains a statement,
        // so its effects and divergence are preserved exactly once.
        if settled_instance_answer(target) == Some(false) {
            let null = self.add_expr(IrExpr::Const(IrConst::Null));
            return self.add_expr(IrExpr::Block {
                stmts: vec![value],
                value: Some(null),
            });
        }
        // A safe cast to a primitive tests and retains its nullable wrapper. Reference targets and
        // erased type parameters already have a reference representation of their own.
        let nullable_target = target.is_nullable();
        let target = target.non_null();
        let runtime_target = if target == Ty::Unit {
            Ty::obj("kotlin/Unit")
        } else {
            target.nullable_boxed().unwrap_or(target)
        };
        // kotlinc's `irLetS(..., irType = Any?)`: a read of an immutable binding is tested and cast
        // in place; any other operand is materialized as a nullable `Any?` reference and evaluated
        // once into a temporary.
        let (declaration, operand_slot, read_type, effective_admits_null, effective_same_erased) =
            match self.stable_value_read(value) {
                Some(slot) => (
                    None,
                    slot,
                    operand_type,
                    admits_null_at_runtime(operand_type),
                    shape.same_erased_upper_bound,
                ),
                None => {
                    if operand_type == Ty::Unit {
                        let unit = self.add_expr(IrExpr::UnitInstance);
                        value = self.add_expr(IrExpr::Block {
                            stmts: vec![value],
                            value: Some(unit),
                        });
                    } else if operand_type.scalar_value_repr().is_some() {
                        let any = Ty::obj("kotlin/Any");
                        value =
                            self.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, any));
                    }
                    let temporary = temporary();
                    let temp_ty = Ty::nullable(Ty::obj("kotlin/Any"));
                    let declaration = self.add_expr(IrExpr::Variable {
                        index: temporary,
                        ty: temp_ty,
                        init: Some(value),
                        named: false,
                    });
                    self.safe_cast_temporaries.insert(declaration);
                    (
                        Some(declaration),
                        temporary,
                        temp_ty,
                        true,
                        runtime_target_erases_to_any(runtime_target, shape.erased),
                    )
                }
            };
        let read = self.add_expr(IrExpr::GetValue(operand_slot));
        self.set_logical_type(read, read_type);
        let matches = if !shape.reified_target && effective_admits_null && effective_same_erased {
            let null = self.add_expr(IrExpr::Const(IrConst::Null));
            self.add_expr(IrExpr::primitive_bin_op(IrBinOp::RefNe, read, null))
        } else {
            let guard_target = if target.nullable_boxed().is_some() {
                runtime_target.non_null()
            } else {
                runtime_target
            };
            // A primitive target always guards with `is T` on the non-null primitive: a `null`
            // fails the guard and yields `null`, so `Int?` (the retained wrapper) is not tested.
            let check = self.instance_check(false, read, guard_target);
            if let IrExpr::TypeOp {
                erased: test_erased,
                ..
            } = &mut self.exprs[check as usize]
            {
                *test_erased = shape.erased;
            }
            check
        };
        let read = self.add_expr(IrExpr::GetValue(operand_slot));
        self.set_logical_type(read, read_type);
        // `as? T` yields `T?`. A concrete primitive already names its boxed wrapper (`Int?`).
        // A type parameter does not: an inline call later substitutes `T` with `Int`, and a
        // success cast recorded as bare `T` unboxes that match and then unboxes the `null`
        // mismatch. Recording `T?` specializes to `Int?`, which stays a boxed reference.
        let cast_target = if runtime_target.is_ty_param() {
            Ty::nullable(runtime_target)
        } else {
            runtime_target
        };
        let cast = self
            .add_expr(IrExpr::type_op(IrTypeOp::Cast, read, cast_target).with_erased(shape.erased));
        let null = self.add_expr(IrExpr::Const(IrConst::Null));
        let result = self.add_expr(IrExpr::When {
            branches: vec![(Some(matches), cast), (None, null)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.whens.safe_casts.insert(result, nullable_target);
        self.set_logical_type(result, Ty::nullable(cast_target));
        match declaration {
            Some(declaration) => self.add_expr(IrExpr::Block {
                stmts: vec![declaration],
                value: Some(result),
            }),
            None => result,
        }
    }

    /// `operand is target` (or `!is`) for a target that admits `null` and is not a reified type
    /// parameter, as kotlinc's `TypeOperatorLowering.lowerInstanceOf` shapes it from the operand's
    /// type: an operand that admits `null` is bound once (`irLetS`) and becomes
    /// `tmp == null || tmp is T`, negated for `!is`; any other operand tests the non-null target,
    /// so `x is String?` for a non-null `x` is `x is String`.
    ///
    /// A stable read is tested in place. Any other operand is evaluated once into the temporary
    /// slot `temporary` allocates, which is asked for only then.
    pub(crate) fn nullable_target_type_test(
        &mut self,
        negated: bool,
        operand: ExprId,
        operand_type: Ty,
        target: Ty,
        temporary: impl FnOnce() -> u32,
    ) -> ExprId {
        let tested = target.non_null();
        if !admits_null_at_runtime(operand_type) {
            return self.instance_check(negated, operand, tested);
        }
        let read = match self.stable_value_read(operand) {
            Some(slot) => TestedOperand::Stable(slot),
            None => TestedOperand::Temporary(temporary()),
        };
        let test = self.null_or_instance(operand, tested, read);
        if negated {
            self.add_negation(test)
        } else {
            test
        }
    }

    /// kotlinc's `irLetS(operand) { tmp -> tmp == null || tmp is target }`, for a nullable
    /// operand tested against a nullable target. `target` is the non-null classifier tested.
    fn null_or_instance(&mut self, operand: ExprId, target: Ty, tested: TestedOperand) -> ExprId {
        let (declaration, slot) = match tested {
            TestedOperand::Stable(slot) => (None, slot),
            TestedOperand::Temporary(slot) => {
                let declaration = self.add_expr(IrExpr::Variable {
                    index: slot,
                    ty: Ty::nullable(Ty::obj("kotlin/Any")),
                    init: Some(operand),
                    named: false,
                });
                self.safe_cast_temporaries.insert(declaration);
                (Some(declaration), slot)
            }
        };
        let nullable_read = self.add_expr(IrExpr::GetValue(slot));
        let null = self.add_expr(IrExpr::Const(IrConst::Null));
        let null_test = self.add_expr(IrExpr::primitive_bin_op(
            IrBinOp::RefEq,
            nullable_read,
            null,
        ));
        let instance_read = self.add_expr(IrExpr::GetValue(slot));
        let instance_test = self.instance_check(false, instance_read, target);
        // `JvmBackendContext.oror` is a plain `when`, not a source `||`: its true branch is a
        // constant and its else branch the instance test's value.
        let true_value = self.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let test = self.add_expr(IrExpr::When {
            branches: vec![(Some(null_test), true_value), (None, instance_test)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.set_logical_type(test, Ty::Boolean);
        match declaration {
            Some(declaration) => {
                let block = self.add_expr(IrExpr::Block {
                    stmts: vec![declaration],
                    value: Some(test),
                });
                self.set_logical_type(block, Ty::Boolean);
                block
            }
            None => test,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SafeCastShape;
    use crate::ir::{IrBinOp, IrBindingStability, IrConst, IrExpr, IrFile, IrTypeOp};
    use crate::types::Ty;

    fn stable_local(ir: &mut IrFile, slot: u32) -> u32 {
        let value = ir.add_expr(IrExpr::GetValue(slot));
        ir.binding_read_stability
            .insert(value, IrBindingStability::Stable);
        value
    }

    #[test]
    fn non_local_safe_cast_to_any_binds_any_temp_and_guards_with_null_check() {
        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let unit_effect = ir.add_expr(IrExpr::Block {
            stmts: vec![arg],
            value: None,
        });
        let result = ir.safe_cast(
            unit_effect,
            Ty::Unit,
            Ty::obj("kotlin/Any"),
            SafeCastShape::default(),
            || 9,
        );
        let IrExpr::Block { stmts, value } = ir.expr(result).clone() else {
            panic!("expected block around temporary: {:?}", ir.expr(result));
        };
        let [decl] = stmts.as_slice() else {
            panic!("expected one temporary declaration: {stmts:?}");
        };
        assert!(ir.safe_cast_temporaries.contains(decl));
        let IrExpr::Variable { ty, .. } = ir.expr(*decl) else {
            panic!("expected temporary Variable");
        };
        assert_eq!(*ty, Ty::nullable(Ty::obj("kotlin/Any")));
        let IrExpr::When { branches, .. } = ir.expr(value.expect("when")) else {
            panic!("expected When");
        };
        let Some(cond) = branches[0].0 else {
            panic!("expected guard condition");
        };
        assert!(matches!(
            ir.expr(cond),
            IrExpr::PrimitiveBinOp { op: IrBinOp::RefNe, rhs, .. }
                if matches!(ir.expr(*rhs), IrExpr::Const(IrConst::Null))
        ));
    }

    #[test]
    fn stable_local_safe_cast_reuses_binding_and_uses_same_erased_null_check() {
        let mut ir = IrFile::default();
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let local = stable_local(&mut ir, 0);
        let result = ir.safe_cast(
            local,
            any_nullable,
            Ty::obj("kotlin/Any"),
            SafeCastShape {
                erased: None,
                same_erased_upper_bound: true,
                reified_target: false,
            },
            || panic!("stable binding must not allocate a temporary"),
        );
        let IrExpr::When { branches, .. } = ir.expr(result) else {
            panic!("expected direct When without temporary block");
        };
        let Some(cond) = branches[0].0 else {
            panic!("expected guard condition");
        };
        assert!(matches!(
            ir.expr(cond),
            IrExpr::PrimitiveBinOp { op: IrBinOp::RefNe, rhs, .. }
                if matches!(ir.expr(*rhs), IrExpr::Const(IrConst::Null))
        ));
    }

    #[test]
    fn stable_scalar_or_unit_local_reuses_binding_directly() {
        let mut ir = IrFile::default();
        let int_local = stable_local(&mut ir, 0);
        let int_cast = ir.safe_cast(
            int_local,
            Ty::Int,
            Ty::obj("kotlin/Any"),
            SafeCastShape::default(),
            || panic!("stable Int local must not allocate a temporary"),
        );
        assert!(matches!(ir.expr(int_cast), IrExpr::When { .. }));

        let unit_local = stable_local(&mut ir, 1);
        let unit_cast = ir.safe_cast(
            unit_local,
            Ty::Unit,
            Ty::obj("kotlin/Any"),
            SafeCastShape::default(),
            || panic!("stable Unit local must not allocate a temporary"),
        );
        assert!(matches!(ir.expr(unit_cast), IrExpr::When { .. }));

        let uint_local = stable_local(&mut ir, 2);
        let uint_cast = ir.safe_cast(
            uint_local,
            Ty::UInt,
            Ty::obj("kotlin/Any"),
            SafeCastShape::default(),
            || panic!("stable UInt local must not allocate a temporary"),
        );
        let IrExpr::When { branches, .. } = ir.expr(uint_cast) else {
            panic!("expected When for stable UInt local");
        };
        let Some(guard) = branches[0].0 else {
            panic!("expected guard for stable UInt local");
        };
        let IrExpr::TypeOp {
            arg: guard_read, ..
        } = ir.expr(guard)
        else {
            panic!("expected TypeOp guard: {:?}", ir.expr(guard));
        };
        assert_eq!(ir.logical_type(*guard_read), Some(Ty::UInt));
        let IrExpr::TypeOp { arg: cast_read, .. } = ir.expr(branches[0].1) else {
            panic!("expected TypeOp cast: {:?}", ir.expr(branches[0].1));
        };
        assert_eq!(ir.logical_type(*cast_read), Some(Ty::UInt));
    }

    #[test]
    fn reified_safe_cast_retains_instance_of_guard() {
        let mut ir = IrFile::default();
        let tp = Ty::ty_param("T@reified", Ty::nullable(Ty::obj("kotlin/Any")));
        let local = stable_local(&mut ir, 0);
        let result = ir.safe_cast(
            local,
            Ty::nullable(Ty::obj("kotlin/Any")),
            tp,
            SafeCastShape {
                erased: None,
                same_erased_upper_bound: true,
                reified_target: true,
            },
            || panic!("stable local must not allocate a temporary"),
        );
        let IrExpr::When { branches, .. } = ir.expr(result) else {
            panic!("expected When");
        };
        let Some(cond) = branches[0].0 else {
            panic!("expected guard condition");
        };
        assert!(matches!(
            ir.expr(cond),
            IrExpr::TypeOp {
                op: IrTypeOp::InstanceOf,
                ..
            }
        ));
    }
}
