//! The lambdas a composable body keeps that are not composable: which of them kotlinc's
//! `ComposerLambdaMemoization` remembers in the composition, and which it leaves as they are.

use super::*;
use crate::fx_hash::HashSet;

const DONT_MEMOIZE: &str = "androidx/compose/runtime/DontMemoize";

/// What `ComposerLambdaMemoization.rememberExpression` does with one non-composable lambda.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::plugins::compose) enum LambdaMemoization {
    /// The lambda captures nothing and the target already hoists such a lambda into a singleton, so
    /// kotlinc leaves it as written.
    Hoisted,
    /// `remember(captures) { lambda }`: the lambda is kept in the composition and rebuilt when one
    /// of the captured values changes. The captures are the value indices in capture order.
    Remembered { captures: Vec<u32> },
    /// The lambda is not memoized.
    Skipped(SkippedLambda),
}

/// Why kotlinc leaves a lambda that captures values un-memoized.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::plugins::compose) enum SkippedLambda {
    /// The lambda carries `@DontMemoize`.
    Annotated,
    /// It captures a `var`, which a memoized lambda would read stale.
    MutableCapture(u32),
}

/// A non-composable lambda written in a composable body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::plugins::compose) struct PlainLambda {
    pub lambda: ExprId,
    pub implementation: FunId,
    pub memoization: LambdaMemoization,
}

/// The non-composable lambdas of the body of a composable function, in source order, other than
/// the `excluded` ones (those the transform handles as composable lambdas or inlines).
///
/// `memoize_without_captures` is kotlinc's `memoizeLambdasWithoutCaptures`: the JVM and JS targets
/// remember a lambda that captures nothing, and a target that hoists it into a singleton does not.
pub(in crate::plugins::compose) fn plain_lambdas(
    ir: &IrFile,
    body: ExprId,
    excluded: &HashSet<ExprId>,
    memoize_without_captures: bool,
) -> Vec<PlainLambda> {
    let mut boxed = HashSet::default();
    let mut lambdas = Vec::new();
    let mut pending = vec![body];
    while let Some(expression) = pending.pop() {
        match &ir.exprs[expression as usize] {
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if matches!(ir.exprs[*init as usize], IrExpr::RefNew { .. }) => {
                boxed.insert(*index);
            }
            IrExpr::Lambda { .. } if !excluded.contains(&expression) => lambdas.push(expression),
            _ => {}
        }
        let before = pending.len();
        match &ir.exprs[expression as usize] {
            // A lambda's body has value slots of its own: only what it captures belongs to this one.
            IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
            _ => crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child)),
        }
        // The children come off the stack in reverse, so source order needs them reversed.
        pending[before..].reverse();
    }
    lambdas
        .into_iter()
        .filter_map(|lambda| {
            let IrExpr::Lambda {
                impl_fn, captures, ..
            } = &ir.exprs[lambda as usize]
            else {
                return None;
            };
            let captured = captures
                .iter()
                .filter_map(|&capture| match ir.exprs[capture as usize] {
                    IrExpr::GetValue(index) => Some(index),
                    _ => None,
                })
                .collect::<Vec<_>>();
            // `@DontMemoize` has source retention, so the checked application is a source one.
            let dont_memoize = crate::types::type_name(DONT_MEMOIZE);
            let annotated = ir
                .function_source_annotations
                .get(impl_fn)
                .is_some_and(|sources| sources.contains(&dont_memoize))
                || ir
                    .function_annotations
                    .get(impl_fn)
                    .is_some_and(|annotations| annotations.declares(dont_memoize));
            let memoization = if !memoize_without_captures && captured.is_empty() {
                LambdaMemoization::Hoisted
            } else if annotated {
                LambdaMemoization::Skipped(SkippedLambda::Annotated)
            } else if let Some(&variable) = captured.iter().find(|index| boxed.contains(index)) {
                LambdaMemoization::Skipped(SkippedLambda::MutableCapture(variable))
            } else {
                LambdaMemoization::Remembered { captures: captured }
            };
            Some(PlainLambda {
                lambda,
                implementation: *impl_fn,
                memoization,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrFunction;

    fn lambda(ir: &mut IrFile, captured: &[u32]) -> ExprId {
        let implementation = ir.add_fun(IrFunction {
            name: "lambda".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let captures = captured
            .iter()
            .map(|&index| ir.add_expr(IrExpr::GetValue(index)))
            .collect();
        ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures,
            sam: None,
            inline_body: None,
        })
    }

    fn block(ir: &mut IrFile, stmts: Vec<ExprId>) -> ExprId {
        ir.add_expr(IrExpr::Block { stmts, value: None })
    }

    #[test]
    fn a_lambda_is_remembered_by_its_captures_unless_it_captures_a_var() {
        let mut ir = IrFile::default();
        let by_value = lambda(&mut ir, &[0, 1]);
        let holder = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: None,
        });
        let variable = ir.add_expr(IrExpr::Variable {
            index: 2,
            ty: Ty::Unit,
            init: Some(holder),
            named: true,
        });
        let by_variable = lambda(&mut ir, &[0, 2]);
        let nothing = lambda(&mut ir, &[]);
        let body = block(&mut ir, vec![by_value, variable, by_variable, nothing]);
        let facts = plain_lambdas(&ir, body, &HashSet::default(), true);
        let decisions = facts
            .iter()
            .map(|fact| fact.memoization.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            decisions,
            [
                LambdaMemoization::Remembered {
                    captures: vec![0, 1]
                },
                LambdaMemoization::Skipped(SkippedLambda::MutableCapture(2)),
                LambdaMemoization::Remembered {
                    captures: Vec::new()
                },
            ]
        );
    }

    #[test]
    fn a_capture_free_lambda_is_hoisted_where_the_target_does_so_and_an_excluded_one_is_absent() {
        let mut ir = IrFile::default();
        let nothing = lambda(&mut ir, &[]);
        let passed = lambda(&mut ir, &[0]);
        let body = block(&mut ir, vec![nothing, passed]);
        let excluded = [passed].into_iter().collect::<HashSet<_>>();
        let facts = plain_lambdas(&ir, body, &excluded, false);
        assert_eq!(
            facts
                .iter()
                .map(|fact| fact.memoization.clone())
                .collect::<Vec<_>>(),
            [LambdaMemoization::Hoisted]
        );
    }

    #[test]
    fn a_var_declared_in_a_lambda_body_does_not_mark_the_enclosing_values() {
        let mut ir = IrFile::default();
        // The nested template declares a boxed local in slot 0, which the enclosing body's own
        // slot 0 (a parameter) does not share.
        let holder = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: None,
        });
        let inner_variable = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Unit,
            init: Some(holder),
            named: true,
        });
        let inner_body = block(&mut ir, vec![inner_variable]);
        let implementation = ir.add_fun(IrFunction {
            name: "lambda".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let outer_captures = vec![ir.add_expr(IrExpr::GetValue(1))];
        let nested_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: outer_captures,
            sam: None,
            inline_body: Some(inner_body),
        });
        let by_parameter = lambda(&mut ir, &[0]);
        let body = block(&mut ir, vec![nested_lambda, by_parameter]);
        let excluded = [nested_lambda].into_iter().collect::<HashSet<_>>();
        let facts = plain_lambdas(&ir, body, &excluded, true);
        assert_eq!(
            facts
                .iter()
                .map(|fact| fact.memoization.clone())
                .collect::<Vec<_>>(),
            [LambdaMemoization::Remembered { captures: vec![0] }]
        );
    }
}
