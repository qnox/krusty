//! kotlinc's `coroutineContext` intrinsic on the targets that realize coroutines on common IR: the
//! read is `Continuation.context` on the enclosing suspend body's own continuation.

use crate::ir::{Callee, ExprId, IrCheckedOperation, IrCoroutineRuntime, IrExpr, IrFile};

/// Realize every checked `coroutineContext` read of `ir` as a read of the `context` property of
/// the continuation the enclosing suspend body runs with.
///
/// The continuation read is the same [`IrExpr::CurrentContinuation`] a
/// `suspendCoroutineUninterceptedOrReturn` block reads, so the state machine and the
/// continuation-parameter pass resolve it where they resolve every other one.
pub(super) fn realize_coroutine_context_reads(ir: &mut IrFile, runtime: IrCoroutineRuntime) {
    let reads: Vec<ExprId> = (0..ir.exprs.len() as ExprId)
        .filter(|&expression| is_coroutine_context_read(ir, expression))
        .collect();
    for read in reads {
        let continuation = ir.add_expr(IrExpr::CurrentContinuation);
        ir.set_logical_type(continuation, runtime.context_receiver_ty);
        ir.exprs[read as usize] =
            IrExpr::Checked(Box::new(IrCheckedOperation::ExternalPropertyRead {
                target: runtime.context,
                dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                receiver: Some(continuation),
                arguments: Vec::new(),
                parameters: Vec::new(),
                result: runtime.context_ty,
                substitutions: Vec::new(),
                source_receiver: Some(runtime.context_receiver_ty),
            }));
    }
}

fn is_coroutine_context_read(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.expr(expression),
        IrExpr::Call { callee, .. }
            if matches!(
                **callee,
                Callee::Intrinsic {
                    operation: crate::ir::IrIntrinsic::CoroutineContext,
                    ..
                }
            )
    )
}
