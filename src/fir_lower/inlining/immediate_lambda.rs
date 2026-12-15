//! Expansion of a directly invoked, checked source lambda.

use super::super::{BodyLowering, FirLoweringFailure};
use super::{lambda_splice_contract, LambdaParameterBinding};
use crate::fir::OriginId;
use crate::ir::{ExprId, IrExpr};

pub(in super::super) fn splice_immediate_lambda(
    lowering: &mut BodyLowering<'_>,
    invocation: ExprId,
    origin: OriginId,
) -> Result<(), FirLoweringFailure> {
    let IrExpr::InvokeFunction { func, .. } = lowering.ir.expr(invocation) else {
        return Err(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin });
    };
    // kotlinc expands the invocation of a function reference written in place (`(::f)(x)`) to the
    // call the reference adapts, as it expands one of a lambda literal. A literal that cannot be
    // expanded is an error; any other function value is invoked, as is a reference or adapter
    // whose shape the splice does not take.
    let literal = match lowering.ir.expr(*func) {
        IrExpr::Lambda {
            impl_fn,
            inline_body: Some(_),
            sam: None,
            ..
        } => Some(*impl_fn),
        _ => None,
    };
    let implementation = match literal {
        Some(implementation) => implementation,
        None => match lowering.ir.expr(*func) {
            IrExpr::CallableReference(_)
            | IrExpr::Lambda {
                inline_body: None,
                sam: None,
                ..
            } => {
                let Some((implementation, ..)) =
                    super::super::source_calls::inline_argument_template(lowering.ir, *func)
                else {
                    return Ok(());
                };
                implementation
            }
            _ => return Ok(()),
        },
    };
    if lowering.ir.suspend_funs.contains(&implementation) {
        return Ok(());
    }
    let spliceable =
        lambda_splice_contract::preflight(lowering.ir, invocation, lowering.next_temporary);
    if spliceable.is_none() && literal.is_none() {
        return Ok(());
    }
    spliceable.ok_or(FirLoweringFailure::ImmediateLambdaExpansionDeclined { origin })?;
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
    if literal.is_some() {
        lowering.ir.flatten_inlined_immediate_lambda(implementation);
    }
    Ok(())
}
