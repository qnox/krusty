//! Runtime identity of function-value conversions on Kotlin/Native and Kotlin/Wasm.

use crate::ir::{IrCallableReferenceTarget, IrExpr, IrFile};
use crate::types::TyKind;

/// Adding suspension to a function value creates a closure on KLIB targets. Its existing adapter
/// still invokes the captured function, but the object has identity equality and no `KCallable`
/// declaration. JVM keeps the original callable reference so it can compare the bound value.
pub(crate) fn realize_suspend_closures(ir: &mut IrFile) {
    for id in 0..ir.exprs.len() {
        let IrExpr::CallableReference(reference) = &ir.exprs[id] else {
            continue;
        };
        if !matches!(
            reference.target,
            IrCallableReferenceTarget::FunctionValueConversion { .. }
        ) {
            continue;
        }
        let Some(source) = reference.declaration_parameters.first() else {
            continue;
        };
        let TyKind::Fun(source) = source.non_null().kind() else {
            continue;
        };
        let function_type = reference.function_type;
        let TyKind::Fun(target) = function_type.non_null().kind() else {
            continue;
        };
        if source.suspend || !target.suspend {
            continue;
        }
        // A suspend lambda counts the continuation in its physical invoke frame.
        let arity =
            u8::try_from(target.params.len() + 1).expect("too many suspend closure parameters");
        ir.exprs[id] = IrExpr::Lambda {
            impl_fn: reference.adapter,
            arity,
            captures: reference
                .captures
                .iter()
                .copied()
                .chain(reference.bound_receiver)
                .collect(),
            sam: None,
            inline_body: None,
        };
        ir.set_logical_type(id as u32, function_type);
    }
}
