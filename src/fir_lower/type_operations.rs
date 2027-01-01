//! Lower checked type operations whose semantics require control flow.

use crate::fir::{FirConversionKind, FirExprId, FirExprKind, OriginId};
use crate::ir::{ExprId, IrBinOp, IrConst, IrExpr, IrTypeOp};
use crate::types::{Ty, TyKind};

use super::{BodyLowering, FirLoweringFailure};

use crate::ir::admits_null_at_runtime;

/// What a run-time type operation names for `target`: `T & Any` is tested through `T`'s compact
/// non-null face, which a reified `T`'s substitution and marker read.
fn runtime_type_operand(target: Ty) -> Ty {
    match target.kind() {
        TyKind::DefinitelyNotNull(parameter) => parameter.definitely_non_null(),
        TyKind::Nullable(inner) => Ty::nullable(runtime_type_operand(inner)),
        _ => target,
    }
}

impl BodyLowering<'_> {
    /// `operand is target` (or `!is`), with the one case the LANGUAGE settles folded.
    ///
    /// `Nothing` has no instances, so no value is one and the answer does not depend on the
    /// operand. There is also no class to test against — `kotlin.Nothing` is uninstantiable by
    /// construction — so a backend asking the question has nothing to ask about, and the JVM
    /// emitter answered it by erasing the target to `java/lang/Object`, which every non-null value
    /// passes. The rule is Kotlin's rather than a target's, so it is settled here, once.
    ///
    /// The operand is still EVALUATED. A settled check folds the answer, not the expression, and an
    /// operand may have effects.
    ///
    /// The target is normalized first. `Nothing` reaches here both as `Ty::Nothing` and as
    /// `Obj("kotlin/Nothing")` depending on where it was written, and matching one spelling would
    /// answer the rule for some programs and not others — so `canonical_semantic` decides it once
    /// rather than this becoming another site that lists both.
    ///
    /// `x is Nothing?` reaches this through the null-or-instance expansion in [`Self::type_test`],
    /// so it becomes `x == null || false` — which is what `Nothing?`, the type of `null` and of
    /// nothing else, means. Safe casts consume the same settled answer before constructing their generic
    /// guard and directly yield `null`, which is the same fact seen from the other side.
    pub(super) fn instance_check(
        &mut self,
        negated: bool,
        operand: crate::ir::ExprId,
        target: crate::types::Ty,
    ) -> crate::ir::ExprId {
        self.ir.instance_check(negated, operand, target)
    }

    /// `operand is target` (or `!is`) as kotlinc's `TypeOperatorLowering.lowerInstanceOf` shapes
    /// it, from the operand's checked type and the target:
    ///
    /// - a reified type-parameter target is tested as written, nullability included, so its
    ///   inline-site marker names `T?`;
    /// - a nullable operand tested against a nullable target is bound once (`irLetS`) and becomes
    ///   `tmp == null || tmp is T`;
    /// - a nullable operand tested against a non-null target with the same erased upper bound
    ///   (`x is T` for `x: T?`, `s is String` for `s: String?`) is the null check `x != null`;
    /// - anything else tests the non-null target, so `x is String?` for a non-null `x` is
    ///   `x is String`.
    ///
    /// `!is` is the negation of the same test: `!(tmp == null || tmp is T)`, `x == null`, or
    /// `x !is T`.
    pub(super) fn type_test(
        &mut self,
        negated: bool,
        operand: ExprId,
        operand_type: Ty,
        target: Ty,
        same_erased_upper_bound: bool,
    ) -> ExprId {
        if self.is_reified_type_parameter(target) {
            return self.instance_check(negated, operand, target);
        }
        if admits_null_at_runtime(target) {
            let next_temporary = &mut self.next_temporary;
            return self.ir.nullable_target_type_test(
                negated,
                operand,
                operand_type,
                target,
                || {
                    let temporary = *next_temporary;
                    *next_temporary = next_temporary
                        .checked_add(1)
                        .expect("too many FIR lowering temporaries");
                    temporary
                },
            );
        }
        if admits_null_at_runtime(operand_type) && same_erased_upper_bound {
            let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
            return self.ir.add_expr(IrExpr::primitive_bin_op(
                if negated {
                    IrBinOp::RefEq
                } else {
                    IrBinOp::RefNe
                },
                operand,
                null,
            ));
        }
        self.instance_check(negated, operand, target.non_null())
    }

    /// Whether `target` (or `target?`) is a reified type parameter, whose test an inline call site
    /// specializes and therefore keeps as written.
    pub(super) fn is_reified_type_parameter(&self, target: Ty) -> bool {
        let TyKind::TyParam(identity, _) = target.non_null().kind() else {
            return false;
        };
        self.index
            .type_parameter_by_semantic_name(identity.as_str())
            .and_then(|parameter| self.index.type_parameter_header(parameter))
            .is_some_and(|header| header.flags.is_reified())
    }

    pub(super) fn type_operation_expression(
        &mut self,
        expression: &crate::fir::FirExpr,
        operation: crate::fir::FirTypeOperation,
        operand_id: FirExprId,
        target: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        // A cast keeps the written type, which its failure message spells; a reified target's
        // marker reads the compact face.
        let written = target;
        let target = runtime_type_operand(target);
        let operand_ty = self
            .body
            .expr(operand_id)
            .ok_or(FirLoweringFailure::MissingExpression(operand_id))?
            .ty
            .get();
        let operand = self.expression(operand_id)?;
        let operand = if operand_ty == Ty::Unit
            && !matches!(operation, crate::fir::FirTypeOperation::SafeCast(_))
        {
            self.unit_value_after_effect(operand, true, expression.origin)
        } else {
            operand
        };
        match operation {
            crate::fir::FirTypeOperation::NotNullAssertion => {
                unreachable!("handled before lowering the operand")
            }
            crate::fir::FirTypeOperation::SafeCast(plan) => {
                self.safe_cast_expression(operand_id, target, &plan)
            }
            crate::fir::FirTypeOperation::Is(plan) => Ok(self.type_test(
                false,
                operand,
                operand_ty,
                target,
                plan.same_erased_upper_bound,
            )),
            crate::fir::FirTypeOperation::NotIs(plan) => Ok(self.type_test(
                true,
                operand,
                operand_ty,
                target,
                plan.same_erased_upper_bound,
            )),
            crate::fir::FirTypeOperation::Cast(plan) => {
                let target = if self.is_reified_type_parameter(target) {
                    target
                } else {
                    written
                };
                let operand = self.declared_cast_operand(operand, plan.declared_operand);
                let cast = self.ir.add_expr(
                    IrExpr::type_op(crate::ir::IrTypeOp::cast_to(target), operand, target)
                        .with_erased(plan.erased)
                        .with_same_erased_upper_bound(plan.same_erased_upper_bound)
                        .with_upcast(plan.statically_satisfied)
                        .with_narrowed_operand(plan.narrowed_operand)
                        .with_parameter_names(
                            plan.parameter_names
                                .and_then(|id| self.body.cast_parameter_names(id))
                                .cloned()
                                .map(Box::new),
                        ),
                );
                self.ir.written_casts.insert(cast);
                Ok(cast)
            }
        }
    }

    /// Lower `value as? T` through the shape every common-IR producer shares
    /// ([`crate::ir::IrFile::safe_cast`]).
    pub(super) fn safe_cast_expression(
        &mut self,
        operand: FirExprId,
        target: Ty,
        plan: &crate::fir::FirCastPlan,
    ) -> Result<ExprId, FirLoweringFailure> {
        // The checker marks `as? T` after Kotlin/Native's `WhileBreakPublishesFalseEdge`: the
        // subject of `while (x !is String) break` is not a `String`, the member `x.length` stays
        // unresolved, and kotlinc-native still answers the cast with that value (`"1"`).
        if plan.trusts_smart_cast {
            if let Some(trusted) = self.smart_cast_already_target(operand, target)? {
                return Ok(trusted);
            }
            let target = target.non_null();
            if target.is_reference() && !self.is_reified_type_parameter(target) {
                let raw = self.expression(operand)?;
                return Ok(self.ir.add_expr(IrExpr::type_op(
                    crate::ir::IrTypeOp::ImplicitCoercion,
                    raw,
                    Ty::nullable(target),
                )));
            }
        }
        let operand_type = self
            .body
            .expr(operand)
            .ok_or(FirLoweringFailure::MissingExpression(operand))?
            .ty
            .get();
        let value = self.expression(operand)?;
        let value = self.declared_cast_operand(value, plan.declared_operand);
        let operand_type = plan.declared_operand.unwrap_or(operand_type);
        let shape = crate::ir::SafeCastShape {
            erased: plan.erased,
            same_erased_upper_bound: plan.same_erased_upper_bound,
            reified_target: self.is_reified_type_parameter(target),
        };
        let next_temporary = &mut self.next_temporary;
        Ok(self.ir.safe_cast(value, operand_type, target, shape, || {
            let temporary = *next_temporary;
            *next_temporary = temporary
                .checked_add(1)
                .expect("too many FIR lowering temporaries");
            temporary
        }))
    }

    /// The operand of `as? T` with its smart cast to `T` removed, when that cast is the whole
    /// reason the operand has type `T`. `None` when the cast is not redundant.
    fn smart_cast_already_target(
        &mut self,
        operand: FirExprId,
        target: Ty,
    ) -> Result<Option<ExprId>, FirLoweringFailure> {
        let Some(expr) = self.body.expr(operand) else {
            return Ok(None);
        };
        let crate::fir::FirExprKind::ImplicitConversion { value, conversion } = &expr.kind else {
            return Ok(None);
        };
        let crate::fir::FirConversionKind::SmartCast { to, .. } = conversion.kind else {
            return Ok(None);
        };
        let target = target.non_null();
        if !target.is_reference()
            || self.is_reified_type_parameter(target)
            || to.get().non_null().canonical_semantic() != target.canonical_semantic()
        {
            return Ok(None);
        }
        let raw = self.expression(*value)?;
        Ok(Some(self.ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            raw,
            Ty::nullable(target),
        ))))
    }

    /// Lower `operand!!` (`FirTypeOperation::NotNullAssertion`), checking the un-smart-casted
    /// value for null before re-applying any outer `SmartCast` conversions so smart-casted
    /// primitives, references, and value classes emit `checkNotNull` before unboxing or casting
    /// just like kotlinc's `CHECK_NOT_NULL`.
    pub(super) fn not_null_assertion_expression(
        &mut self,
        operand_id: FirExprId,
        target: Ty,
        origin: OriginId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let mut raw_id = operand_id;
        let mut smart_casts = Vec::new();
        while let Some(expr) = self.body.expr(raw_id) {
            let FirExprKind::ImplicitConversion { value, conversion } = &expr.kind else {
                break;
            };
            let FirConversionKind::SmartCast {
                to,
                same_erased_upper_bound,
                upcast,
            } = conversion.kind
            else {
                break;
            };
            smart_casts.push((to.get(), same_erased_upper_bound, upcast));
            raw_id = *value;
        }
        let raw_ty = self
            .body
            .expr(raw_id)
            .ok_or(FirLoweringFailure::MissingExpression(raw_id))?
            .ty
            .get();
        let raw = self.expression(raw_id)?;
        let raw = if raw_ty == Ty::Unit {
            self.unit_value_after_effect(raw, true, origin)
        } else {
            raw
        };
        let asserted = self.ir.add_expr(IrExpr::NotNullAssert {
            operand: raw,
            check: crate::ir::NullCheck::Source,
        });
        if smart_casts.is_empty() {
            return Ok(if raw_ty != target {
                self.ir.set_logical_type(asserted, raw_ty.non_null());
                self.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    asserted,
                    target,
                ))
            } else {
                asserted
            });
        }
        self.ir.set_logical_type(asserted, raw_ty.non_null());
        let mut current = asserted;
        let mut current_ty = raw_ty.non_null();
        let last = smart_casts.len() - 1;
        for (idx, (to, same_erased_upper_bound, upcast)) in
            smart_casts.into_iter().rev().enumerate()
        {
            let effective_to = if idx == last && to.is_nullable() && !target.is_nullable() {
                to.non_null()
            } else {
                to
            };
            let op = if self.is_reified_type_parameter(effective_to) {
                IrTypeOp::ImplicitCoercion
            } else {
                IrTypeOp::smart_cast(effective_to)
            };
            current = self.ir.add_expr(
                IrExpr::type_op(op, current, effective_to)
                    .with_same_erased_upper_bound(same_erased_upper_bound)
                    .with_upcast(upcast)
                    .with_flow_proven(true),
            );
            self.ir.set_logical_type(current, effective_to);
            current_ty = effective_to;
        }
        if current_ty != target {
            current =
                self.ir
                    .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, current, target));
        }
        Ok(current)
    }
}

#[cfg(test)]
mod tests {
    use crate::fir::{
        BodyOwnerId, FirBody, FirExpr, FirExprKind, FirStatement, FirStatementKind,
        FirTypeOperation, OriginId, ResolvedModuleIndex, ResolvedTy,
    };
    use crate::ir::{IrBinOp, IrConst, IrExpr, IrFile, IrTypeOp};
    use crate::types::Ty;

    use super::super::lower_body;
    use crate::ir::settled_instance_answer;

    fn resolved(ty: Ty) -> ResolvedTy {
        ResolvedTy::new(ty).unwrap()
    }

    #[test]
    fn the_settled_answer_normalizes_both_nothing_representations() {
        assert_eq!(settled_instance_answer(Ty::Nothing), Some(false));
        assert_eq!(
            settled_instance_answer(Ty::obj("kotlin/Nothing")),
            Some(false)
        );
    }

    /// Lower `<a literal> is/!is Nothing` as the only root of a body, and answer the `IrExpr` the
    /// root produced together with the file it was built in.
    fn collect_type_ops(ir: &IrFile, id: crate::ir::ExprId, operations: &mut Vec<(IrTypeOp, Ty)>) {
        if let IrExpr::TypeOp {
            op, type_operand, ..
        } = ir.expr(id)
        {
            operations.push((*op, *type_operand));
        }
        crate::ir::for_each_child(&ir.exprs, id, &mut |child| {
            collect_type_ops(ir, child, operations);
        });
    }

    fn lowered_nothing_check(operation: FirTypeOperation) -> (IrFile, crate::ir::ExprId) {
        let origin = OriginId::from_raw(0);
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let operand = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::Int),
            kind: FirExprKind::Constant(crate::fir::FirConstant::Int(7)),
        });
        let check = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::Boolean),
            kind: FirExprKind::TypeOperation {
                operation,
                operand,
                target: resolved(Ty::Nothing),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(check),
        });
        body.push_root(statement);

        let mut ir = IrFile::default();
        let root = lower_body(body, &ResolvedModuleIndex::default(), &mut ir)
            .expect("a settled check lowers");
        let produced = *root.roots.last().expect("one root");
        (ir, produced)
    }

    /// A safe cast to `Nothing` evaluates its operand and directly produces `null`. Retaining the
    /// generic guarded shape would also retain an unreachable checked-cast branch; backends still
    /// have to verify unreachable branch types, so the language-settled cast must disappear here.
    #[test]
    fn a_safe_cast_to_nothing_keeps_its_operand_and_drops_the_unreachable_cast() {
        let origin = OriginId::from_raw(0);
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let operand = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::obj("kotlin/Any")),
            kind: FirExprKind::Constant(crate::fir::FirConstant::Int(7)),
        });
        let cast = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::nullable(Ty::Nothing)),
            kind: FirExprKind::TypeOperation {
                operation: FirTypeOperation::SafeCast(Default::default()),
                operand,
                target: resolved(Ty::Nothing),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(cast),
        });
        body.push_root(statement);

        let mut ir = IrFile::default();
        let root = lower_body(body, &ResolvedModuleIndex::default(), &mut ir)
            .expect("a safe cast to Nothing lowers");
        let produced = ir.expr(*root.roots.last().expect("one root")).clone();

        let IrExpr::Block { stmts, value } = produced else {
            panic!("a safe cast lowers to a block, got {produced:?}");
        };
        assert_eq!(stmts.len(), 1, "the operand is evaluated exactly once");
        assert!(
            matches!(ir.expr(stmts[0]), IrExpr::Const(IrConst::Int(7))),
            "the operand remains the statement, got {:?}",
            ir.expr(stmts[0])
        );
        let value = value.expect("a safe cast produces a value");
        assert!(
            matches!(ir.expr(value), IrExpr::Const(IrConst::Null)),
            "the result is the exact null value, got {:?}",
            ir.expr(value)
        );
    }

    /// `as? T` produces `T?`. The success cast must name that nullable type parameter so a later
    /// inline specialization of `T` to a primitive stays on the boxed wrapper.
    #[test]
    fn a_safe_cast_to_a_type_parameter_casts_the_nullable_parameter() {
        let origin = OriginId::from_raw(0);
        let parameter = Ty::ty_param("T@safecast", Ty::obj("kotlin/Any"));
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let operand = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::obj("kotlin/Any")),
            kind: FirExprKind::Constant(crate::fir::FirConstant::Int(7)),
        });
        let cast = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::nullable(parameter)),
            kind: FirExprKind::TypeOperation {
                operation: FirTypeOperation::SafeCast(Default::default()),
                operand,
                target: resolved(parameter),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(cast),
        });
        body.push_root(statement);

        let mut index = ResolvedModuleIndex::default();
        index
            .publish_type_parameters_atomically(
                crate::fir::DeclarationId::from_raw(0),
                [(
                    0,
                    "T".to_string(),
                    "T@safecast".to_string(),
                    crate::fir::ResolvedTypeParameterFlags::new(
                        crate::types::TypeVariance::Invariant,
                        true,
                        true,
                    ),
                    [(Ty::obj("kotlin/Any"), false)],
                )],
            )
            .expect("publish reified type parameter");

        let mut ir = IrFile::default();
        let lowered =
            lower_body(body, &index, &mut ir).expect("a safe cast to a type parameter lowers");
        let mut operations = Vec::new();
        for &root in &lowered.roots {
            collect_type_ops(&ir, root, &mut operations);
        }

        assert!(
            operations
                .iter()
                .any(|(op, ty)| { *op == IrTypeOp::InstanceOf && *ty == parameter }),
            "the guard tests the non-null parameter, got {operations:?}"
        );
        assert!(
            operations
                .iter()
                .any(|(op, ty)| { *op == IrTypeOp::Cast && *ty == Ty::nullable(parameter) }),
            "the success cast names T?, got {operations:?}"
        );
    }

    #[test]
    fn a_non_reified_safe_cast_to_an_any_bounded_type_parameter_uses_a_null_check() {
        let origin = OriginId::from_raw(0);
        let parameter = Ty::ty_param("T@safecast", Ty::obj("kotlin/Any"));
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let operand = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::obj("kotlin/Any")),
            kind: FirExprKind::Constant(crate::fir::FirConstant::Int(7)),
        });
        let cast = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::nullable(parameter)),
            kind: FirExprKind::TypeOperation {
                operation: FirTypeOperation::SafeCast(Default::default()),
                operand,
                target: resolved(parameter),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(cast),
        });
        body.push_root(statement);

        let mut ir = IrFile::default();
        let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir)
            .expect("a non-reified safe cast to a type parameter lowers");
        let mut operations = Vec::new();
        for &root in &lowered.roots {
            collect_type_ops(&ir, root, &mut operations);
        }

        assert!(
            operations
                .iter()
                .any(|(op, ty)| { *op == IrTypeOp::Cast && *ty == Ty::nullable(parameter) }),
            "the success cast names T?, got {operations:?}"
        );
        assert!(
            operations.iter().all(|(op, _)| *op != IrTypeOp::InstanceOf),
            "an Any-erased non-reified temporary safe cast must not emit InstanceOf: {operations:?}"
        );
        let root = *lowered.roots.last().expect("one root");
        let IrExpr::Block {
            value: Some(when_id),
            ..
        } = ir.expr(root)
        else {
            panic!("expected block around temporary: {:?}", ir.expr(root));
        };
        let IrExpr::When { branches, .. } = ir.expr(*when_id) else {
            panic!("expected When: {:?}", ir.expr(*when_id));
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
    fn a_negated_nullable_test_types_each_synthesized_boolean_value() {
        let origin = OriginId::from_raw(0);
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let operand = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
            kind: FirExprKind::Constant(crate::fir::FirConstant::Null),
        });
        let check = body.add_expr(FirExpr {
            origin,
            ty: resolved(Ty::Boolean),
            kind: FirExprKind::TypeOperation {
                operation: FirTypeOperation::NotIs(crate::fir::FirTypeTestPlan {
                    same_erased_upper_bound: false,
                }),
                operand,
                target: resolved(Ty::nullable(Ty::obj("sample/Item"))),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(check),
        });
        body.push_root(statement);

        let mut ir = IrFile::default();
        let lowered = lower_body(body, &ResolvedModuleIndex::default(), &mut ir)
            .expect("a negated nullable test lowers");
        let negation = *lowered.roots.last().expect("one root");
        let IrExpr::PrimitiveBinOp {
            op: IrBinOp::Eq,
            lhs: block,
            ..
        } = ir.expr(negation)
        else {
            panic!("the source !is is a negation, got {:?}", ir.expr(negation));
        };
        let IrExpr::Block {
            value: Some(when), ..
        } = ir.expr(*block)
        else {
            panic!(
                "the unstable operand is bound once, got {:?}",
                ir.expr(*block)
            );
        };

        assert_eq!(ir.checked_type(*when), Some(Ty::Boolean));
        assert_eq!(ir.checked_type(*block), Some(Ty::Boolean));
        assert_eq!(ir.checked_type(negation), Some(Ty::Boolean));
    }

    /// kotlinc does not fold a type test against `Nothing`: the test stays a type operation on
    /// the operand, and each backend answers it from its own representation.
    #[test]
    fn a_nothing_check_stays_a_type_operation_on_its_operand() {
        for (operation, expected) in [
            (
                FirTypeOperation::Is(crate::fir::FirTypeTestPlan {
                    same_erased_upper_bound: false,
                }),
                IrTypeOp::InstanceOf,
            ),
            (
                FirTypeOperation::NotIs(crate::fir::FirTypeTestPlan {
                    same_erased_upper_bound: false,
                }),
                IrTypeOp::NotInstanceOf,
            ),
        ] {
            let (ir, produced_id) = lowered_nothing_check(operation);
            let IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                ..
            } = ir.expr(produced_id).clone()
            else {
                panic!("{operation:?}: a check stays a type operation");
            };
            assert_eq!(op, expected, "{operation:?}");
            assert_eq!(type_operand, Ty::Nothing, "{operation:?}");
            assert!(
                matches!(ir.expr(arg), IrExpr::Const(IrConst::Int(7))),
                "{operation:?}: the operand is tested, got {:?}",
                ir.expr(arg)
            );
        }
    }

    fn lower_smart_cast_not_null(
        raw_ty: Ty,
        smart_cast_to: Ty,
        target: Ty,
    ) -> (IrFile, crate::ir::ExprId) {
        let origin = OriginId::from_raw(0);
        let mut body = FirBody::new(BodyOwnerId::from_raw(1));
        let local = body.allocate_local_value();
        let decl = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Local {
                target: local,
                ty: resolved(raw_ty),
                mutable: false,
                lateinit: false,
                deferred: false,
                initializer: None,
                conversion: None,
            },
        });
        body.push_root(decl);
        let param = body.add_expr(FirExpr {
            origin,
            ty: resolved(raw_ty),
            kind: FirExprKind::ValueRead(local),
        });
        let smart_cast = body.add_expr(FirExpr {
            origin,
            ty: resolved(smart_cast_to),
            kind: FirExprKind::ImplicitConversion {
                value: param,
                conversion: crate::fir::FirConversion {
                    origin,
                    kind: super::FirConversionKind::SmartCast {
                        to: resolved(smart_cast_to),
                        same_erased_upper_bound: false,
                        upcast: false,
                    },
                },
            },
        });
        let assertion = body.add_expr(FirExpr {
            origin,
            ty: resolved(target),
            kind: FirExprKind::TypeOperation {
                operation: FirTypeOperation::NotNullAssertion,
                operand: smart_cast,
                target: resolved(target),
            },
        });
        let statement = body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(assertion),
        });
        body.push_root(statement);

        let mut ir = IrFile::default();
        let root = lower_body(body, &ResolvedModuleIndex::default(), &mut ir)
            .expect("not-null assertion lowers");
        let produced_id = *root.roots.last().expect("assertion root");
        (ir, produced_id)
    }

    #[test]
    fn not_null_assertion_checks_before_smart_cast_primitive_unboxing() {
        let (ir, produced_id) = lower_smart_cast_not_null(Ty::nullable(Ty::Int), Ty::Int, Ty::Int);
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = ir.expr(produced_id)
        else {
            panic!(
                "expected outer coercion to Int, got {:?}",
                ir.expr(produced_id)
            );
        };
        assert_eq!(*type_operand, Ty::Int);
        assert_eq!(ir.logical_type(*arg), Some(Ty::Int));
        let IrExpr::NotNullAssert { operand, .. } = ir.expr(*arg) else {
            panic!(
                "expected NotNullAssert inside SmartCast, got {:?}",
                ir.expr(*arg)
            );
        };
        assert!(matches!(ir.expr(*operand), IrExpr::GetValue(_)));
    }

    #[test]
    fn not_null_assertion_narrows_nullable_smart_cast_before_cast() {
        let (ir, produced_id) = lower_smart_cast_not_null(
            Ty::nullable(Ty::obj("kotlin/Any")),
            Ty::nullable(Ty::Int),
            Ty::Int,
        );
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = ir.expr(produced_id)
        else {
            panic!("expected coercion to Int, got {:?}", ir.expr(produced_id));
        };
        assert_eq!(*type_operand, Ty::Int);
        let IrExpr::NotNullAssert { operand, .. } = ir.expr(*arg) else {
            panic!(
                "expected NotNullAssert inside SmartCast, got {:?}",
                ir.expr(*arg)
            );
        };
        assert!(matches!(ir.expr(*operand), IrExpr::GetValue(_)));
    }
}
