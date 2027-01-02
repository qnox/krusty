//! The safe calls `JvmSafeCallChainFoldingLowering` folds into an elvis chain: which ones qualify,
//! and the rewrite that inlines a right-hand safe call into the chain.

use crate::fir::{FirExprId, FirExprKind};
use crate::ir::{ExprId, IrBinOp, IrConst, IrExpr, IrTypeOp};
use crate::types::Ty;

use super::expression::BottomAssertionCoercion;
use super::{BodyLowering, ElvisChainLink, FirLoweringFailure};

impl BodyLowering<'_> {
    pub(super) fn elvis_expression(
        &mut self,
        expression_id: FirExprId,
        lhs: FirExprId,
        rhs: FirExprId,
        expression_ty: Ty,
        bottom_assertion: Option<BottomAssertionCoercion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let discarded = self.discarded_expression == Some(expression_id);
        // Set only while this elvis is the next link of an enclosing chain.
        let chain_link = self.elvis_chain_start.take();
        let chain_start = chain_link.map(|link| link.start);
        let lhs_expression = lhs;
        let first_link_node = self.ir.exprs.len();
        let lhs_value = self.expression(lhs)?;
        let lhs_is_safe_call = matches!(
            self.ir.expr(lhs_value),
            IrExpr::Block {
                value: Some(guard),
                ..
            } if self.ir.null_guards.contains(guard)
        );
        let inlined = lhs_is_safe_call
            && match chain_link {
                Some(link) => {
                    link.follows_safe_call_head
                        && self.safe_call_selects_non_null_reference(lhs_expression)
                }
                None => {
                    !discarded
                        && self.safe_call_selects_non_null_scalar(lhs_expression)
                        && !self.safe_call_selects_inline_call(lhs_value)
                }
            };
        if inlined {
            let elvis_lines = self.body.expression_debug_lines(expression_id);
            return self.safe_call_inlined_into_chain(
                (lhs_value, rhs),
                chain_link,
                (elvis_lines.start, elvis_lines.end),
                expression_ty,
                bottom_assertion,
            );
        }
        let temporary = self.allocate_temporary();
        let variable = self.ir.add_expr(IrExpr::Variable {
            index: temporary,
            ty: self
                .body
                .expr(lhs)
                .ok_or(FirLoweringFailure::MissingExpression(lhs))?
                .ty
                .get(),
            init: Some(lhs_value),
            named: false,
        });
        // The temporary is a variable declaration: kotlinc restores its line before the store, so
        // an inlined call's result adaptation belongs to it, as to a source initializer.
        self.ir.mark_early_safe_call_result_adaptation(lhs_value);
        // fir2ir declares the temporary where the elvis starts: for a later link of a chain, where
        // the chain starts. Its store marks that line, after a multi-line left side has marked its
        // own.
        let start =
            chain_start.unwrap_or_else(|| self.body.expression_debug_lines(expression_id).start);
        if start != 0 {
            self.ir.elvis_temporaries.insert(variable, start);
            self.ir.set_start_line_if_absent(variable, start);
            self.ir.set_source_line(variable, start);
        }
        let condition_lhs = self.ir.add_expr(IrExpr::GetValue(temporary));
        let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, condition_lhs, null));
        let next_link = match self.body.expr(rhs).map(|rhs| &rhs.kind) {
            Some(FirExprKind::Elvis { lhs: next, .. }) => Some(*next),
            _ => None,
        };
        let chained = next_link.is_some();
        if chained && start != 0 {
            self.elvis_chain_start = Some(ElvisChainLink {
                start,
                follows_safe_call_head: chain_link.is_none() && lhs_is_safe_call,
            });
        }
        let elvis_ty = bottom_assertion
            .filter(|_| expression_ty == Ty::Nothing)
            .map(BottomAssertionCoercion::target)
            .unwrap_or(expression_ty);
        let rhs = self.lower_expression(
            rhs,
            bottom_assertion.map(|c| BottomAssertionCoercion::Direct(c.target())),
        );
        self.elvis_chain_start = None;
        let rhs = rhs?;
        let rhs = self.coerce_result(rhs, elvis_ty);
        let lhs = self.ir.add_expr(IrExpr::GetValue(temporary));
        let lhs = self.coerce_result(lhs, elvis_ty);
        let result = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), rhs), (None, lhs)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir.set_logical_type(result, elvis_ty);
        // The fold's right-side condition marks the elvis's line. Where the right side is the
        // chain's next link, kotlinc's chain marks that link's operand line there instead, and the
        // last link marks the line the chain started on.
        let line = match (next_link, chain_start) {
            (Some(next), _) => self.body.expression_debug_lines(next).start,
            (None, Some(chain_start)) => chain_start,
            (None, None) => self.body.expression_debug_lines(expression_id).source,
        };
        self.ir.whens.elvises.insert(result, line);
        if let Some(chain_start) = chain_start {
            // fir2ir builds a chain left-nested, `(a ?: b) ?: c`, so every link after the first is
            // an elvis starting where the chain starts; folding the chain leaves that link's
            // temporary and null test at that position, in the chain's block.
            self.ir.whens.elvis_chain_links.insert(result);
            let position = crate::ir::IrNodePosition {
                start_line: Some(chain_start),
                source_line: Some(chain_start),
                end_line: Some(self.body.expression_debug_lines(expression_id).end)
                    .filter(|&end| end != 0),
                ..crate::ir::IrNodePosition::default()
            };
            self.ir
                .settle_positions(first_link_node..self.ir.exprs.len(), position);
        }
        // An elvis over a safe call is one more guard of that call's chain: its left value's null
        // check joins the chain's, and every `null` reaches the right side. In a chain only the
        // head and the safe call right after a safe-call head do (`a?.f() ?: b?.g() ?: c`, when `g`
        // returns a value that is not nullable); a later link's left operand is a value the folded
        // chain tests.
        let over_safe_call = lhs_is_safe_call
            && match chain_link {
                None => true,
                Some(link) => {
                    link.follows_safe_call_head && self.safe_call_selects_non_null(lhs_expression)
                }
            };
        if over_safe_call {
            self.ir.null_guards.insert(result);
            self.ir.elvis_safe_call_guards.insert(result);
        }
        Ok(self.ir.add_expr(IrExpr::Block {
            stmts: vec![variable],
            value: Some(result),
        }))
    }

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
                && ty.scalar_value_repr().is_none()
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
                !ty.admits_null() && ty.scalar_value_repr().is_some()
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

    /// The right side of a safe-call head, itself a safe call that selects a non-null reference,
    /// or the head safe call itself when it selects a non-null scalar:
    /// `JvmSafeCallChainFoldingLowering` inlines its branches into the elvis, so its `null` goes to
    /// the fallback and its selected value leaves the guard at the elvis's type.
    pub(super) fn safe_call_inlined_into_chain(
        &mut self,
        (safe_call, rhs): (ExprId, FirExprId),
        chain_link: Option<ElvisChainLink>,
        (elvis_start, elvis_end): (u32, u32),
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
        let (next_chain_start, follows_safe_call_head, guard_chain_line, selector_exit_line) =
            match chain_link {
                Some(link) => (link.start, false, link.start, 0),
                None => (elvis_start, true, 0, elvis_start),
            };
        let chained = matches!(
            self.body.expr(rhs).map(|rhs| &rhs.kind),
            Some(FirExprKind::Elvis { .. })
        );
        if chained && next_chain_start != 0 {
            self.elvis_chain_start = Some(ElvisChainLink {
                start: next_chain_start,
                follows_safe_call_head,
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
                    chain_line: guard_chain_line,
                    selector_exit_line,
                }
            }
            other => other,
        };
        self.ir.exprs[guard as usize] = IrExpr::When {
            branches: vec![(Some(condition), fallback), (None, selector)],
            origin,
        };
        self.ir.whens.exhaustive.insert(guard, elvis_ty);
        self.ir.elvis_safe_call_guards.insert(guard);
        self.ir.set_logical_type(guard, elvis_ty);
        self.ir.set_logical_type(safe_call, elvis_ty);
        if elvis_end != 0 {
            self.ir.set_end_line(guard, elvis_end);
        }
        Ok(safe_call)
    }
}
