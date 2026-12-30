//! The safe calls `JvmSafeCallChainFoldingLowering` folds into an elvis chain: which ones qualify,
//! and the rewrite that inlines a right-hand safe call into the chain.

use crate::fir::{FirExprId, FirExprKind};
use crate::ir::{ExprId, IrExpr, IrTypeOp};
use crate::types::Ty;

use super::expression::BottomAssertionCoercion;
use super::{BodyLowering, ElvisChainLink, FirLoweringFailure};

impl BodyLowering<'_> {
    /// Whether the safe call at `expression` selects a value that is not nullable, so its folded
    /// branch yields a value no later check of the chain can find `null`.
    pub(super) fn safe_call_selects_non_null(&self, expression: FirExprId) -> bool {
        let Some(FirExprKind::SafeCall { selector, .. }) = self
            .body
            .expr(expression)
            .map(|expression| &expression.kind)
        else {
            return false;
        };
        self.body
            .expr(*selector)
            .is_some_and(|checked| !checked.ty.get().admits_null())
            && !self.body.is_enhanced_result(*selector)
    }

    /// Whether the safe call at `expression` selects a reference that is not nullable.
    pub(super) fn safe_call_selects_non_null_reference(&self, expression: FirExprId) -> bool {
        let Some(FirExprKind::SafeCall { selector, .. }) = self
            .body
            .expr(expression)
            .map(|expression| &expression.kind)
        else {
            return false;
        };
        self.body.expr(*selector).is_some_and(|checked| {
            let ty = checked.ty.get();
            !ty.admits_null()
                && !ty.is_jvm_scalar()
                && ty
                    .obj_internal()
                    .is_some_and(|classifier| !self.ir.is_value_class_name(classifier))
        }) && !self.body.is_enhanced_result(*selector)
    }

    /// Whether the safe call at `expression` selects a primitive that is not nullable. kotlinc reads
    /// such a selector at the elvis's own primitive type, so no second null test follows it.
    pub(super) fn safe_call_selects_non_null_scalar(&self, expression: FirExprId) -> bool {
        let Some(FirExprKind::SafeCall { receiver, selector }) = self
            .body
            .expr(expression)
            .map(|expression| &expression.kind)
        else {
            return false;
        };
        // A safe call after another is a link of kotlinc's chain folding, which has its own rule.
        let chained = matches!(
            self.body
                .expr(receiver.value)
                .map(|receiver| &receiver.kind),
            Some(FirExprKind::SafeCall { .. })
        );
        !chained
            && self.body.expr(*selector).is_some_and(|checked| {
                let ty = checked.ty.get();
                !ty.admits_null() && ty.is_jvm_scalar()
            })
            && !self.body.is_enhanced_result(*selector)
    }

    /// The selector of the safe call lowered to `safe_call` and the values it wraps.
    fn safe_call_selector_nodes(&self, safe_call: ExprId) -> impl Iterator<Item = ExprId> + '_ {
        let first = match self.ir.expr(safe_call) {
            IrExpr::Block {
                value: Some(guard), ..
            } => match self.ir.expr(*guard) {
                IrExpr::When { branches, .. } => branches.last().map(|&(_, selector)| selector),
                _ => None,
            },
            _ => None,
        };
        std::iter::successors(first, |&node| match self.ir.expr(node) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => Some(*arg),
            IrExpr::Block {
                value: Some(value), ..
            } => Some(*value),
            _ => None,
        })
    }

    /// Whether the selector of the safe call lowered to `safe_call` is an inline call: its frame
    /// ends in the rows and markers the folded layout of a plain call does not have.
    pub(super) fn safe_call_selects_inline_call(&self, safe_call: ExprId) -> bool {
        self.safe_call_selector_nodes(safe_call).any(|node| {
            self.ir.inline_call_sites.contains(&node)
                || self.ir.external_inline_expansions.contains(&node)
                || self.ir.compiled_inline_call(node).is_some()
                || matches!(
                    self.ir.expr(node),
                    IrExpr::Call { callee, .. }
                        if callee
                            .source_function()
                            .is_some_and(|function| self.ir.inline_fns.contains(&function))
                )
        })
    }

    /// The right side of a safe-call head, itself a safe call that selects a non-null reference:
    /// `JvmSafeCallChainFoldingLowering` inlines its branches into the chain, so its `null` goes to
    /// the next link and its selected value leaves the chain unchecked. The safe call's own guard
    /// takes the next link where it would yield `null`.
    pub(super) fn safe_call_inlined_into_chain(
        &mut self,
        (safe_call, rhs): (ExprId, FirExprId),
        chain_start: u32,
        elvis_ty: Ty,
        bottom_assertion: Option<BottomAssertionCoercion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let IrExpr::Block {
            value: Some(guard), ..
        } = self.ir.expr(safe_call).clone()
        else {
            unreachable!("a safe call is a block over its guard");
        };
        let IrExpr::When { branches, origin } = self.ir.expr(guard).clone() else {
            unreachable!("a safe call's value is its guard");
        };
        let [(Some(condition), _), (None, selector)] = branches.as_slice() else {
            unreachable!("a safe call's guard has a null arm and a selector");
        };
        let (condition, selector) = (*condition, *selector);
        let chained = matches!(
            self.body.expr(rhs).map(|rhs| &rhs.kind),
            Some(FirExprKind::Elvis { .. })
        );
        if chained && chain_start != 0 {
            self.elvis_chain_start = Some(ElvisChainLink {
                start: chain_start,
                follows_safe_call_head: false,
            });
        }
        let fallback = self.lower_expression(
            rhs,
            bottom_assertion.map(|c| BottomAssertionCoercion::Direct(c.target())),
        );
        self.elvis_chain_start = None;
        let fallback = self.coerce_result(fallback?, elvis_ty);
        // kotlinc folds the safe call into the elvis, so its selector is read at the elvis's own
        // type; the safe call's nullable join around it does not exist.
        let selector = match self.ir.expr(selector) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if type_operand.is_nullable() => *arg,
            _ => selector,
        };
        let selector = self.coerce_result(selector, elvis_ty);
        let origin = match origin {
            crate::ir::IrWhenOrigin::SafeCallGuard { guarded_local, .. } => {
                crate::ir::IrWhenOrigin::SafeCallGuard {
                    guarded_local,
                    chain_line: chain_start,
                }
            }
            other => other,
        };
        self.ir.exprs[guard as usize] = IrExpr::When {
            branches: vec![(Some(condition), fallback), (None, selector)],
            origin,
        };
        self.ir.whens.exhaustive.insert(guard, elvis_ty);
        self.ir.set_logical_type(guard, elvis_ty);
        self.ir.set_logical_type(safe_call, elvis_ty);
        Ok(safe_call)
    }
}
