//! Expansion of a directly invoked, checked source lambda.

use super::super::{BodyLowering, FirLoweringFailure};
use super::{lambda_splice_contract, LambdaParameterBinding};
use crate::fir::OriginId;
use crate::ir::{ExprId, IrExpr};

pub(in super::super) fn splice_immediate_lambda(
    lowering: &mut BodyLowering<'_>,
    invocation: ExprId,
    origin: OriginId,
    must_splice_lambda: bool,
) -> Result<bool, FirLoweringFailure> {
    let IrExpr::InvokeFunction { func, .. } = lowering.ir.expr(invocation) else {
        return Err(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin });
    };
    // kotlinc expands the invocation of a function reference written in place (`(::f)(x)`) to the
    // call the reference adapts, as it expands one of a lambda literal. A literal that cannot be
    // expanded is an error (as is any lambda planned as directly inlined); any other function value
    // is invoked, as is a reference or adapter whose shape the splice does not take.
    let literal = match lowering.ir.expr(*func) {
        IrExpr::Lambda {
            impl_fn,
            inline_body: Some(_),
            sam: None,
            ..
        } => Some(*impl_fn),
        _ => None,
    };
    if must_splice_lambda && literal.is_none() {
        return Err(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin });
    }
    if literal.is_none() {
        match lowering.ir.expr(*func) {
            IrExpr::CallableReference(_)
            | IrExpr::Lambda {
                inline_body: None,
                sam: None,
                ..
            } if super::super::source_calls::inline_argument_template(lowering.ir, *func)
                .is_some() => {}
            _ => return Ok(false),
        }
    }
    let spliceable =
        lambda_splice_contract::preflight(lowering.ir, invocation, lowering.next_temporary, false);
    if spliceable.is_none() && literal.is_none() {
        return Ok(false);
    }
    spliceable.ok_or(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin })?;
    // A reference invoked where it is written is no argument, so it takes no place among the
    // lifted callables.
    let func = *func;
    if let IrExpr::CallableReference(reference) = &mut lowering.ir.exprs[func as usize] {
        reference.lifting = None;
    }
    let first_expanded = lowering.ir.exprs.len();
    lowering
        .splice_inline_lambda(
            invocation,
            LambdaParameterBinding::Declared {
                callee: None,
                default_entry: false,
                default_lambda: None,
                specialization: None,
            },
        )
        .ok_or(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin })?;
    lowering.settle_inline_expansion_positions(first_expanded);
    if let Some(implementation) = literal {
        lowering.ir.flatten_inlined_immediate_lambda(implementation);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::super::dependency_templates::DependencyTemplateCache;
    use super::super::super::tests::lower_single_source;
    use super::super::super::{BodyLowering, BodyScopes};
    use super::splice_immediate_lambda;
    use crate::fir::{BodyOwnerId, FirBody, OriginId, ResolvedModuleIndex};
    use crate::fx_hash::HashMap;
    use crate::ir::IrExpr;
    use crate::types::Ty;

    #[test]
    fn planned_direct_lambda_declines_instead_of_falling_back_to_closure() {
        let mut ir = lower_single_source("fun f() {}", "DirectSpliceMustNotFallback");
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        });
        let invoke = ir.add_expr(IrExpr::InvokeFunction {
            func: lambda,
            args: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            owner: None,

            stray_argument_end: false,
        });
        let index = ResolvedModuleIndex::default();
        let body = FirBody::new(BodyOwnerId::from_raw(0));
        let mut templates = DependencyTemplateCache::default();
        let mut lowering = BodyLowering::new(
            &body,
            &index,
            &mut ir,
            false,
            BodyScopes {
                capture_slots: HashMap::default(),
                local_callable_scopes: Vec::new(),
                published_local_callables: HashMap::default(),
            },
            &mut templates,
        );
        let err = splice_immediate_lambda(&mut lowering, invoke, OriginId::from_raw(0), true)
            .expect_err("planned direct lambda with missing inline body must not fall back");
        assert!(matches!(
            err,
            crate::fir_lower::FirLoweringFailure::ImmediateLambdaExpansionDeclined { .. }
        ));
    }
}
