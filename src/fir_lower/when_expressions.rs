//! Lower checked `when` decisions into common IR.
//!
//! The checker publishes one FIR identity for a subject and every predicate use. This boundary
//! materializes the subject once, as kotlinc's `tmp_subject`, and redirects those uses to it.
//!
//! Lowering owns only that semantic shape: it records the temporary and every use reads it.
//! Removing the physical store/load pair when the subject is read once belongs to the JVM
//! backend's bytecode temporaries pass, never to this module.

use crate::fir::{
    FirConversion, FirConversionKind, FirExprId, FirExprKind, FirExpressionDebugLines,
    FirRuntimeFunction, FirWhenBranch, FirWhenCondition, FirWhenSubjectNumericEquality,
    LocalValueId, OriginId, ResolvedTy,
};
use crate::ir::{Callee, ExprId, IrBinOp, IrExpr, IrIntrinsic, IrTypeOp};
use crate::types::Ty;

use super::{BodyLowering, FirLoweringFailure, LoweringState};

/// A checked `when` as lowering consumes it.
pub(super) struct CheckedWhen<'a> {
    pub(super) origin: OriginId,
    pub(super) subject: Option<FirExprId>,
    pub(super) subject_variable: Option<LocalValueId>,
    pub(super) branches: &'a [FirWhenBranch],
    pub(super) result_ty: Ty,
    pub(super) deeply_exhaustive: bool,
    pub(super) subject_failure: Option<&'a FirRuntimeFunction>,
    pub(super) lines: FirExpressionDebugLines,
}

impl BodyLowering<'_> {
    /// The condition of a `when` branch. A `&&`, `||` or conditional over constants has a known
    /// value, but kotlinc's codegen does not see one and keeps the branch, so the value stays
    /// inside a block.
    fn branch_condition(&mut self, condition: FirExprId) -> Result<ExprId, FirLoweringFailure> {
        let lowered = self.expression(condition)?;
        self.ir.mark_early_inline_result_adaptation(lowered);
        if !matches!(self.ir.expr(lowered), IrExpr::Const(_))
            || super::constant_evaluation::is_constant_to_codegen(
                self.body,
                condition,
                self.ir
                    .reference
                    .has(crate::kotlin_version::Quirk::OperationOverConstantBranchIsFolded),
            )
        {
            return Ok(lowered);
        }
        Ok(self.ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(lowered),
        }))
    }

    /// Lower an `if` / `else if` chain into a single `IrWhenOrigin::If` expression, matching
    /// fir2ir, distributing outer widening/unit conversions onto each leaf arm and stopping before
    /// any `else` that carries another conversion, constant-folds, or wraps a block.
    pub(super) fn conditional_expression(
        &mut self,
        expression_id: FirExprId,
        result_ty: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let mut branches = Vec::new();
        let mut outer_conversions: Vec<FirConversion> = Vec::new();
        let mut current = expression_id;
        let mut root_deeply_exhaustive = None;
        loop {
            let expression = self
                .body
                .expr(current)
                .ok_or(FirLoweringFailure::MissingExpression(current))?;
            let FirExprKind::Conditional {
                condition,
                then_branch,
                then_conversion,
                else_branch,
                else_conversion,
                deeply_exhaustive,
            } = &expression.kind
            else {
                unreachable!("conditional_expression only visits FirExprKind::Conditional");
            };
            let root_exhaustive = *root_deeply_exhaustive.get_or_insert(*deeply_exhaustive);
            let drops_outer_widening = result_ty == Ty::Unit || !root_exhaustive;

            let condition = self.branch_condition(*condition)?;
            let then_branch =
                self.lower_conditional_branch(*then_branch, *then_conversion, &outer_conversions)?;
            branches.push((Some(condition), then_branch));

            let distributable_else_conversion = match else_conversion
                .map(|conversion| conversion.kind)
            {
                None
                | Some(
                    FirConversionKind::NullabilityWidening { .. } | FirConversionKind::CoerceToUnit,
                ) => true,
                Some(_) => false,
            };
            if distributable_else_conversion
                && self.constants.fold(self.body, *else_branch).is_none()
                && matches!(
                    self.body.expr(*else_branch).map(|expr| &expr.kind),
                    Some(FirExprKind::Conditional { .. })
                )
            {
                if let Some(conversion) = *else_conversion {
                    let keep = match conversion.kind {
                        FirConversionKind::NullabilityWidening { .. } => !drops_outer_widening,
                        FirConversionKind::CoerceToUnit => true,
                        _ => false,
                    };
                    if keep {
                        outer_conversions.push(conversion);
                    }
                }
                current = *else_branch;
                continue;
            }

            let else_branch =
                self.lower_conditional_branch(*else_branch, *else_conversion, &outer_conversions)?;
            branches.push((None, else_branch));
            break;
        }
        let conditional = self.ir.add_expr(IrExpr::When {
            branches,
            origin: crate::ir::IrWhenOrigin::If,
        });
        // The checker decided whether fir2ir types this `if` by its checked result; a `Unit` one
        // is a statement, whatever its branches' values.
        if result_ty == Ty::Unit || !root_deeply_exhaustive.unwrap_or(false) {
            self.ir.whens.exhaustive.insert(conditional, Ty::Unit);
        }
        Ok(conditional)
    }

    fn lower_conditional_branch(
        &mut self,
        branch: FirExprId,
        conversion: Option<FirConversion>,
        outer_conversions: &[FirConversion],
    ) -> Result<ExprId, FirLoweringFailure> {
        if let Some(coercion) = conversion
            .filter(|conversion| matches!(conversion.kind, FirConversionKind::CoerceToUnit))
        {
            let lowered = self.expression(branch)?;
            let first_conversion = self.ir.exprs.len();
            let positioned = self.converted_type(branch, None)?.canonical_semantic() != Ty::Unit;
            let converted = self.unit_value_after_effect(lowered, positioned, coercion.origin);
            self.ir
                .settle_positions_of(first_conversion..self.ir.exprs.len(), lowered);
            return Ok(converted);
        }
        let mut lowered = self.expression_with_conversion(branch, conversion)?;
        let mut current_ty = self.converted_type(branch, conversion)?;
        for &outer in outer_conversions.iter().rev() {
            match outer.kind {
                FirConversionKind::NullabilityWidening { to } => {
                    if crate::types::value_conversion(current_ty, to.get())
                        == Some(crate::types::ValueConversion::NullabilityWidening)
                    {
                        let prev = lowered;
                        let first_conversion = self.ir.exprs.len();
                        lowered = self.lowered_with_conversion(prev, current_ty, Some(outer))?;
                        self.ir
                            .settle_positions_of(first_conversion..self.ir.exprs.len(), prev);
                        current_ty = to.get();
                    }
                }
                FirConversionKind::CoerceToUnit => {
                    let prev = lowered;
                    let first_conversion = self.ir.exprs.len();
                    let positioned = current_ty.canonical_semantic() != Ty::Unit;
                    lowered = self.unit_value_after_effect(prev, positioned, outer.origin);
                    self.ir
                        .settle_positions_of(first_conversion..self.ir.exprs.len(), prev);
                    current_ty = Ty::Unit;
                }
                _ => unreachable!("only distributable conversions enter outer_conversions"),
            }
        }
        Ok(lowered)
    }

    pub(super) fn when_expression(
        &mut self,
        checked: CheckedWhen<'_>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let CheckedWhen {
            origin,
            subject,
            subject_variable,
            branches,
            result_ty,
            deeply_exhaustive,
            subject_failure,
            lines,
        } = checked;
        let line = lines.source;
        let mut prefix = Vec::new();
        let subject_expression = subject;
        let subject = match (subject, subject_variable) {
            (Some(subject), Some(variable)) => {
                let subject_value = self.value_slot(variable);
                let read = self.when_subject_read(subject_value, Some(subject), Some(variable));
                self.set_expression_state(subject, LoweringState::Lowered(read));
                Some(subject_value)
            }
            (Some(subject), None) => Some({
                let subject_expression = self
                    .body
                    .expr(subject)
                    .ok_or(FirLoweringFailure::MissingExpression(subject))?;
                let subject_ty = subject_expression.ty.get();
                let value = self.expression(subject)?;

                let (declaration, subject_value) = self.value_temporary(value, subject_ty);
                prefix.push(declaration);
                let read = self.when_subject_read(subject_value, Some(subject), None);
                self.set_expression_state(subject, LoweringState::Lowered(read));
                subject_value
            }),
            (None, None) => None,
            (None, Some(variable)) => {
                return Err(FirLoweringFailure::MalformedWhenSubjectVariable(variable));
            }
        };

        let mut lowered_branches = Vec::with_capacity(branches.len());
        for branch in branches {
            let mut condition = None;
            for candidate in branch.conditions.iter().copied() {
                let candidate = match candidate {
                    FirWhenCondition::SubjectEquals {
                        candidate,
                        mode,
                        numeric,
                        nullable_ieee754,
                    } => {
                        // fir2ir builds the subject comparison, and the subject read in it, at
                        // the condition's own offsets.
                        let line = self.body.expression_debug_lines(candidate).source;
                        let candidate = self.expression(candidate)?;
                        let subject = subject.ok_or(FirLoweringFailure::MissingWhenSubject {
                            origin: branch.origin,
                        })?;
                        let read =
                            self.when_subject_read(subject, subject_expression, subject_variable);
                        let (subject, candidate) =
                            self.when_subject_equality_operands(read, candidate, numeric);
                        let comparison = match nullable_ieee754 {
                            Some(operand) => self.ir.add_expr(IrExpr::Call {
                                callee: Box::new(Callee::Intrinsic {
                                    operation: IrIntrinsic::Ieee754Equals {
                                        operand: operand.get(),
                                    },
                                    ret: Ty::Boolean,
                                }),
                                dispatch_receiver: None,
                                args: vec![subject, candidate],
                            }),
                            None => self.ir.add_expr(IrExpr::Equality {
                                op: IrBinOp::Eq,
                                mode,
                                lhs: subject,
                                rhs: candidate,
                            }),
                        };
                        if line != 0 {
                            self.ir.set_source_line(read, line);
                            self.ir.set_source_line(subject, line);
                            self.ir.set_source_line(comparison, line);
                        }
                        comparison
                    }
                    FirWhenCondition::Predicate(candidate) => {
                        // fir2ir reads the subject afresh in each condition (`is T`, `in r`), at
                        // that condition's offsets, so the read carries the condition's line.
                        if let (Some(expression), Some(temporary)) = (subject_expression, subject) {
                            let read = self.when_subject_read(
                                temporary,
                                Some(expression),
                                subject_variable,
                            );
                            let line = self.body.expression_debug_lines(candidate).source;
                            if line != 0 {
                                self.ir.set_source_line(read, line);
                            }
                            self.set_expression_state(expression, LoweringState::Lowered(read));
                        }
                        self.branch_condition(candidate)?
                    }
                };
                condition = Some(match condition {
                    Some(previous) => {
                        let either = self.short_circuit_or(previous, candidate);
                        // fir2ir joins the conditions at the first one's start offset, so the
                        // line the `||` marks ahead of its operands is the first condition's.
                        if let Some(line) = self.ir.source_line(previous).filter(|&line| line != 0)
                        {
                            self.ir.set_source_line(either, line);
                        }
                        either
                    }
                    None => candidate,
                });
            }
            if let Some(guard) = branch.guard {
                let guard = self.branch_condition(guard)?;
                condition = Some(match condition {
                    Some(previous) => self.short_circuit_and(previous, guard),
                    None => guard,
                });
            }
            lowered_branches.push((
                condition,
                self.expression_with_conversion(branch.result, branch.result_conversion)?,
            ));
        }

        // fir2ir builds the implicit `else` of an exhaustive subject `when` as a call passing the
        // subject to the selected failure, at the `when`'s own offsets.
        let failure = match (subject_failure, subject) {
            (Some(function), Some(slot)) => {
                let read = self.when_subject_read(slot, subject_expression, subject_variable);
                // Reaching the fallback of an exhaustive `when` proves the subject is non-null.
                // Preserve that conversion in the common IR so a serialized body can pass the
                // nullable subject to the failure function's non-null parameter as kotlinc does.
                let argument = match function.parameters.as_ref() {
                    [parameter]
                        if !parameter.is_nullable()
                            && self.ir.logical_type(read).is_some_and(Ty::is_nullable) =>
                    {
                        let cast = self.ir.add_expr(IrExpr::type_op(
                            IrTypeOp::ImplicitCoercion,
                            read,
                            *parameter,
                        ));
                        self.ir.set_logical_type(cast, *parameter);
                        cast
                    }
                    _ => read,
                };
                let call = self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::External {
                        delegated_forwarder: None,
                        target: function.function,
                        default_provider: None,
                        params: function.parameters.to_vec(),
                        ret: function.result,
                        substitutions: Vec::new(),
                        defaults: Vec::new(),
                        extension_receiver_parameter: None,
                        operator: None,
                    }),
                    dispatch_receiver: None,
                    args: vec![argument],
                });
                self.ir.set_logical_type(call, function.result);
                if line != 0 {
                    self.ir.set_source_line(read, line);
                    self.ir.set_source_line(call, line);
                }
                let failure = crate::ir::complete_bottom_value(self.ir, call, function.result);
                self.ir.set_logical_type(failure, function.result);
                lowered_branches.push((None, failure));
                true
            }
            (Some(_), None) => {
                return Err(FirLoweringFailure::MissingWhenSubject { origin });
            }
            (None, _) => false,
        };
        let when = self.ir.add_expr(IrExpr::When {
            branches: lowered_branches,
            origin: crate::ir::IrWhenOrigin::When,
        });
        if !prefix.is_empty() {
            self.ir.whens.temporary_subjects.insert(when);
        }
        // fir2ir gives a `when` without branches no `IrWhen` at all, only the block holding its
        // subject, so it has no `when` line of its own.
        if line != 0 && !branches.is_empty() {
            self.ir.whens.source_lines.insert(when, line);
        }
        if !lines.positionless {
            self.ir.set_start_offset(when, lines.start_offset);
        }
        let has_else = failure || branches.iter().any(|branch| branch.conditions.is_empty());
        // Every `when` with an `else`, and one the checker proved exhaustive without it (whatever
        // its result, `Unit` included), is exhaustive; the checker also decided whether fir2ir types
        // it by its checked result.
        if has_else || deeply_exhaustive {
            let result_ty = if deeply_exhaustive {
                result_ty
            } else {
                Ty::Unit
            };
            self.ir.whens.exhaustive.insert(when, result_ty);
        }
        if prefix.is_empty() {
            Ok(when)
        } else {
            // The block holding the subject is the checked expression; the `when` inside it yields
            // the same value.
            self.ir.set_logical_type(when, result_ty);
            Ok(self.ir.add_expr(IrExpr::Block {
                stmts: prefix,
                value: Some(when),
            }))
        }
    }

    /// A fresh read of the selected subject value. A declared subject keeps the checked local's
    /// stability on every predicate read, so nullable type tests can reuse that exact binding
    /// instead of introducing another snapshot temporary.
    ///
    /// Every read has the subject's checked type, as fir2ir's `irGet` of the subject variable
    /// does, whichever condition reads it: a backend's dispatch on it reads that type, and a
    /// lowering that asks whether the read needs converting (`RangeContainsLowering`'s
    /// `castIfNecessary`) must see the plain variable read kotlinc sees, not an untyped value
    /// that it would convert and then store in a temporary of its own.
    fn when_subject_read(
        &mut self,
        subject: u32,
        subject_expression: Option<FirExprId>,
        subject_variable: Option<LocalValueId>,
    ) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(subject));
        if let Some(subject_ty) = subject_expression
            .and_then(|subject| self.body.expr(subject))
            .map(|subject| subject.ty.get())
        {
            self.ir.set_logical_type(read, subject_ty);
        }
        if let Some(stability) = subject_variable
            .and_then(|variable| self.binding_stability.get(&variable))
            .copied()
        {
            self.ir.binding_read_stability.insert(read, stability);
        }
        read
    }

    /// Materialize the resolver's exact numeric equality plan. The declared subject stays a
    /// reference, so unboxing remains distinct from a later widening (`Float` to `Double`).
    fn when_subject_equality_operands(
        &mut self,
        subject: ExprId,
        candidate: ExprId,
        numeric: Option<FirWhenSubjectNumericEquality>,
    ) -> (ExprId, ExprId) {
        let Some(numeric) = numeric else {
            return (subject, candidate);
        };
        let subject = self.coerce_when_operand(subject, numeric.subject_unbox);
        let subject = numeric
            .subject_widening
            .map(|target| self.coerce_when_operand(subject, target))
            .unwrap_or(subject);
        let candidate = numeric
            .candidate_widening
            .map(|target| self.coerce_when_operand(candidate, target))
            .unwrap_or(candidate);
        (subject, candidate)
    }

    fn coerce_when_operand(&mut self, value: ExprId, target: ResolvedTy) -> ExprId {
        self.ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            value,
            target.get(),
        ))
    }
}
