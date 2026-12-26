//! `if` chains, subjectless `when`s and the short-circuit operators.
//!
//! A KLIB serializes all of them as one `when` whose origin names the source form, with an `else`
//! as a final branch whose condition is the constant `true`. Each lowers as checked FIR lowers
//! that form: `&&` and `||` as a two-branch `when` recorded as a short circuit, an `if` chain as
//! one nested two-branch `when` per `if`, and a subjectless `when` as one flat `when`.

use super::safe_calls::NullProvenRead;
use super::{mismatch, unsupported, BodyLowering, Lowered};
use crate::ir::{complete_bottom_value, ExprId, IrConst, IrExpr, IrShortCircuitKind};
use crate::metadata::klib_ir::tree::{KlibIrBranch, KlibIrExprId, KlibIrExprKind, KlibIrStatement};
use crate::metadata::klib_ir::KlibIrConstant;
use crate::types::Ty;

use super::super::decline::KlibBodyDeclineReason;

impl BodyLowering<'_> {
    /// A `when` of the source form `origin`, typed `ty`. The branches are lowered before the
    /// shape is checked, so a body that uses an unmodelled form inside any other `when` declines
    /// by that form.
    pub(super) fn conditional(
        &mut self,
        branches: &[KlibIrBranch],
        origin: Option<&str>,
        ty: Ty,
    ) -> Lowered<ExprId> {
        match origin {
            Some("IF") => self.if_chain(branches, ty),
            // A compiler-generated `when`, such as a data class member's, carries no source
            // origin; its branches are evaluated in order as a subjectless `when`'s are.
            Some("WHEN") => self.subjectless_when(branches, ty, false),
            None => self.subjectless_when(branches, ty, true),
            Some("ANDAND") => self.short_circuit(branches, ty, IrShortCircuitKind::And),
            Some("OROR") => self.short_circuit(branches, ty, IrShortCircuitKind::Or),
            Some(_) => unsupported("a `when` of another origin than `if`, `when`, `&&` or `||`"),
        }
    }

    /// `a && b`, serialized as `when { a -> b; else -> false }`, or `a || b`, serialized as
    /// `when { a -> true; else -> b }`. Checked FIR lowering builds the same `when` around the
    /// two lowered operands, with a constant of its own, and records it as the short circuit.
    fn short_circuit(
        &mut self,
        branches: &[KlibIrBranch],
        ty: Ty,
        kind: IrShortCircuitKind,
    ) -> Lowered<ExprId> {
        let [first, second] = branches else {
            return Err(mismatch(
                "a short-circuit operator has other than two branches",
            ));
        };
        if ty != Ty::Boolean || !self.has_else(branches) {
            return Err(mismatch(
                "a short-circuit operator is not a `Boolean` `when` with an `else`",
            ));
        }
        let (rhs, constant) = match kind {
            IrShortCircuitKind::And => (first.result, second.result),
            IrShortCircuitKind::Or => (second.result, first.result),
        };
        let expected = kind == IrShortCircuitKind::Or;
        if !matches!(
            self.arena.expr(constant).kind,
            KlibIrExprKind::Const(KlibIrConstant::Boolean(value)) if value == expected
        ) {
            return Err(mismatch(
                "a short-circuit operator's constant branch is not its operator's",
            ));
        }
        let lhs = self.operand(first.condition, Ty::Boolean)?;
        // The right operand runs only where the left held (`&&`) or failed (`||`).
        let proofs = self.region_condition_proofs(
            first.condition,
            kind == IrShortCircuitKind::And,
            &[KlibIrStatement::Expression(rhs)],
        );
        let entered = self.enter_null_proofs(proofs);
        let rhs = self.operand(rhs, Ty::Boolean);
        self.leave_null_proofs(entered);
        let rhs = rhs?;
        let constant = self.ir.add_expr(IrExpr::Const(IrConst::Boolean(expected)));
        let branches = match kind {
            IrShortCircuitKind::And => vec![(Some(lhs), rhs), (None, constant)],
            IrShortCircuitKind::Or => vec![(Some(lhs), constant), (None, rhs)],
        };
        let when = self.ir.add_expr(IrExpr::When {
            branches,
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir.short_circuits.insert(when, kind);
        self.ir.set_logical_type(when, Ty::Boolean);
        Ok(when)
    }

    /// The reads `branch`'s failed condition proves non-null in the branches that follow it,
    /// `later` and the `else` result `otherwise`: a `var` qualifies when none of them assigns it.
    fn failed_condition_proofs(
        &self,
        branch: &KlibIrBranch,
        later: &[KlibIrBranch],
        otherwise: Option<KlibIrExprId>,
    ) -> Vec<NullProvenRead> {
        let region = later
            .iter()
            .flat_map(|branch| [branch.condition, branch.result])
            .chain(otherwise)
            .map(KlibIrStatement::Expression)
            .collect::<Vec<_>>();
        self.region_condition_proofs(branch.condition, false, &region)
    }

    /// The branches of `branches` that have a condition, and the `else` result if the last
    /// branch is an `else`.
    fn split_else<'b>(
        &self,
        branches: &'b [KlibIrBranch],
    ) -> Lowered<(&'b [KlibIrBranch], Option<KlibIrExprId>)> {
        let (conditions, otherwise) = match (self.has_else(branches), branches.split_last()) {
            (true, Some((otherwise, conditions))) => {
                let marker = self.arena.expr(otherwise.condition);
                if self.ty(marker, "`else` condition")? != Ty::Boolean {
                    return Err(KlibBodyDeclineReason::ImplicitConversion);
                }
                (conditions, Some(otherwise.result))
            }
            _ => (branches, None),
        };
        if conditions.is_empty() {
            return unsupported("a `when` without a condition");
        }
        Ok((conditions, otherwise))
    }

    /// A subjectless `when`. With an `else` it is one flat `when` recorded as exhaustive at its
    /// type; without one it is a `Unit` statement checked FIR lowering records nothing for. Its
    /// branch results are lowered as written: the checker converts none of them.
    ///
    /// A `generated` one's `else`, after a single branch testing a field read against `null`,
    /// reads that field as proven non-null.
    fn subjectless_when(
        &mut self,
        branches: &[KlibIrBranch],
        ty: Ty,
        generated: bool,
    ) -> Lowered<ExprId> {
        let (conditions, otherwise) = self.split_else(branches)?;
        // kotlinc's `else` of a `when` it proved exhaustive is the failure its fall-through is;
        // common IR records the `when` as exhaustive without one, as checked FIR lowering does.
        let proven_exhaustive =
            otherwise.is_some_and(|otherwise| self.no_branch_matched(otherwise));
        let otherwise = otherwise.filter(|_| !proven_exhaustive);
        if otherwise.is_none() && !proven_exhaustive && ty != Ty::Unit {
            return Err(mismatch("a `when` without an `else` is not typed `Unit`"));
        }
        let mut lowered = Vec::with_capacity(branches.len());
        // Each branch runs where its condition holds and every earlier one failed.
        let mut failed = Vec::new();
        for (index, branch) in conditions.iter().enumerate() {
            let condition = self.operand(branch.condition, Ty::Boolean)?;
            let proofs = self.branch_condition_proofs(branch.condition, branch.result);
            let entered = self.enter_null_proofs(proofs);
            let result = self.when_result(branch.result, ty);
            self.leave_null_proofs(entered);
            lowered.push((Some(condition), result?));
            let proofs = self.failed_condition_proofs(branch, &conditions[index + 1..], otherwise);
            failed.extend(self.enter_null_proofs(proofs));
        }
        if let Some(otherwise) = otherwise {
            let proof = match conditions {
                [only] if generated => self.generated_null_test(only.condition),
                _ => None,
            }
            .filter(|proof| !self.null_proven.contains(proof));
            if let Some(proof) = &proof {
                self.null_proven.insert(proof.clone());
            }
            let result = self.when_result(otherwise, ty);
            if let Some(proof) = &proof {
                self.null_proven.remove(proof);
            }
            lowered.push((None, result?));
        }
        self.leave_null_proofs(failed);
        let when = self.ir.add_expr(IrExpr::When {
            branches: lowered,
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        if otherwise.is_some() || proven_exhaustive {
            self.ir.whens.exhaustive.insert(when, ty);
        }
        Ok(when)
    }

    /// Whether `result` is exactly kotlinc's call of `noWhenBranchMatchedException()`.
    fn no_branch_matched(&self, result: KlibIrExprId) -> bool {
        matches!(
            &self.arena.expr(result).kind,
            KlibIrExprKind::Call { access, super_qualifier: None }
                if access.type_arguments.is_empty()
                    && super::calls::arguments(access).is_empty()
                    && matches!(
                        &access.symbol.signature,
                        crate::metadata::klib_ir::KlibIrSignature::Public(callee)
                            if self.builtins.operator(callee)
                                == Some(super::super::ir_builtins::BuiltinOperator::NoWhenBranchMatched)
                    )
        )
    }

    /// A subjectless `when`'s branch result: the value itself, of the `when`'s type or `Nothing`,
    /// or, in a `Unit` `when`, whatever the branch evaluates.
    fn when_result(&mut self, result: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if ty == Ty::Unit {
            return self.branch(result, true);
        }
        let lowered = self.branch(result, false)?;
        self.branch_result_value(result, lowered, ty)
    }

    /// An `if`-`else if` chain. `if (a) x else if (b) y else z` is `if (a) x else (if (b) y else
    /// z)`: checked FIR lowering nests one two-branch `when` per `if`, gives a missing final
    /// `else` an empty `Unit` block, and records a `Unit` `if` as an exhaustive statement. Each
    /// inner `if` is an expression of the chain's type, as the expression lowering of the
    /// outermost one records it.
    fn if_chain(&mut self, branches: &[KlibIrBranch], ty: Ty) -> Lowered<ExprId> {
        let (conditions, otherwise) = self.split_else(branches)?;
        let mut lowered = Vec::with_capacity(conditions.len());
        // Each branch runs where its condition holds and every earlier one failed.
        let mut failed = Vec::new();
        for (index, branch) in conditions.iter().enumerate() {
            let condition = self.operand(branch.condition, Ty::Boolean)?;
            let proofs = self.branch_condition_proofs(branch.condition, branch.result);
            let entered = self.enter_null_proofs(proofs);
            let result = self.if_result(branch.result, ty);
            self.leave_null_proofs(entered);
            lowered.push((condition, result?));
            let proofs = self.failed_condition_proofs(branch, &conditions[index + 1..], otherwise);
            failed.extend(self.enter_null_proofs(proofs));
        }
        let otherwise = otherwise.map(|otherwise| self.if_result(otherwise, ty));
        self.leave_null_proofs(failed);
        let mut otherwise = match otherwise.transpose()? {
            Some(otherwise) => otherwise,
            None if ty == Ty::Unit => {
                let empty = self.ir.add_expr(IrExpr::Block {
                    stmts: Vec::new(),
                    value: None,
                });
                self.typed(empty, Ty::Unit)
            }
            None => return Err(mismatch("an `if` without an `else` is not typed `Unit`")),
        };
        for (index, (condition, result)) in lowered.into_iter().enumerate().rev() {
            let conditional = self.ir.add_expr(IrExpr::When {
                branches: vec![(Some(condition), result), (None, otherwise)],
                origin: crate::ir::IrWhenOrigin::Synthesized,
            });
            // The checker records a `Unit` `if` as an exhaustive statement, whether or not it has
            // an `else`.
            if ty == Ty::Unit {
                self.ir.whens.exhaustive.insert(conditional, Ty::Unit);
            }
            otherwise = if index == 0 {
                conditional
            } else {
                self.ir.set_logical_type(conditional, ty);
                let completed = complete_bottom_value(self.ir, conditional, ty);
                self.ir.set_logical_type(completed, ty);
                completed
            };
        }
        Ok(otherwise)
    }

    /// An `if` branch converted to the `if`'s type `ty` as the checker converts it. A value of
    /// another type than `ty` declines, unless it is `Nothing`, which needs no conversion. In a
    /// `Unit` `if`, a branch of any other type, and a `Unit` effect the checker gives a value of
    /// its own, is followed by the `Unit` value.
    fn if_result(&mut self, result: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if ty != Ty::Unit {
            let lowered = self.branch(result, false)?;
            return self.branch_result_value(result, lowered, ty);
        }
        let lowered = self.branch(result, true)?;
        let converted = match self.lowered_type(lowered) {
            Ty::Nothing => false,
            Ty::Unit => self.unit_effect_requires_value(self.coerced_value(result))?,
            _ => true,
        };
        if !converted {
            return Ok(lowered);
        }
        let unit = self.ir.add_expr(IrExpr::UnitInstance);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![lowered],
            value: Some(unit),
        });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    /// A branch result. A statement form is placed in a block of its own, as the source places
    /// it; a branch whose value is `discarded` drops the KLIB's coercion to `Unit`.
    fn branch(&mut self, result: KlibIrExprId, discarded: bool) -> Lowered<ExprId> {
        if !self.is_source_expression(result) {
            return self.statement_block(result);
        }
        if discarded {
            self.discarded(result)
        } else {
            self.expression(result)
        }
    }

    /// [`Self::branch_value`] of `lowered`, the lowering of the branch result `result`: a read of
    /// a value the surrounding conditions prove non-null is the smart cast to its non-null type.
    pub(super) fn branch_result_value(
        &mut self,
        result: KlibIrExprId,
        lowered: ExprId,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let actual = self.lowered_type(lowered);
        if actual.is_nullable() && !ty.is_nullable() {
            // A branch writes its value as a block of that one expression.
            let mut read = result;
            while let KlibIrExprKind::Block {
                statements,
                origin: None,
            } = &self.arena.expr(read).kind
            {
                let [KlibIrStatement::Expression(only)] = statements.as_slice() else {
                    break;
                };
                read = *only;
            }
            if let Some(proven) = self.null_proven_read(read, lowered, actual, ty)? {
                return self.branch_value(proven, ty);
            }
        }
        self.branch_value(lowered, ty)
    }

    /// `lowered` as a branch value of type `ty`: a value of `ty` or a diverging one as it is, a
    /// value of the non-null type `ty` widens as the checker widens it, and a value of another
    /// subtype of `ty` is a value of `ty`.
    pub(super) fn branch_value(&mut self, lowered: ExprId, ty: Ty) -> Lowered<ExprId> {
        let actual = self.lowered_type(lowered);
        if super::is_value_of(actual, ty) || actual == Ty::Nothing {
            return Ok(lowered);
        }
        if let Some(widened) = self.nullable_widening(lowered, actual, ty) {
            return Ok(widened);
        }
        self.upcast(lowered, actual, ty)
            .ok_or(KlibBodyDeclineReason::ImplicitConversion)
    }
}
