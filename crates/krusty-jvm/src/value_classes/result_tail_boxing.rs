//! Boxing a value-class result where the consumer's slot is erased: a lambda's `() -> T` and a
//! function returning `Any`. Each tail of the result that yields the unboxed carrier is boxed; a
//! lambda boxes only a primitive carrier, since a reference one already satisfies `Object`.

use super::{box_wrap, erase, is_ref, value_class_name, Under};
use krusty::ir::{Callee, ExprId, IrExpr, IrFile};
use krusty::types::{Ty, TyKind, TypeName};

/// Box an unboxed value-class result at every tail position of `id` (recursing `when`/block/return
/// tails). `prim_only` (the lambda `() -> T` case) boxes only a primitive-underlying result — a
/// reference one already satisfies the erased `Object`; the `Any`-return case (`prim_only = false`)
/// boxes any, so an `is X`/`as X` on the result holds.
pub(super) fn box_vc_tail(
    ir: &mut IrFile,
    id: ExprId,
    under: &Under,
    rets: &[Ty],
    prim_only: bool,
) {
    match &ir.exprs[id as usize] {
        IrExpr::When { branches, .. } => {
            let rs: Vec<ExprId> = branches.iter().map(|(_, r)| *r).collect();
            for r in rs {
                box_vc_tail(ir, r, under, rets, prim_only);
            }
        }
        IrExpr::Block { value: Some(v), .. } => {
            let v = *v;
            box_vc_tail(ir, v, under, rets, prim_only);
        }
        // A statement-only block (`{ … ; return x }`) tails on its last statement.
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                box_vc_tail(ir, last, under, rets, prim_only);
            }
        }
        IrExpr::Return(Some(v)) => {
            let v = *v;
            box_vc_tail(ir, v, under, rets, prim_only);
        }
        // A supertype return-coercion (`make(): W` → `Any?`) wraps the value — box the INNER value, so
        // the coercion then just widens the boxed `X` (a no-op), rather than boxing the coercion result.
        // A coercion to the carrier (`stamp.x` → `Int`) must keep that carrier; boxing it first turns
        // `.x` into `checkcast Number; intValue`.
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if !prim_only && is_ref(type_operand) => {
            let arg = *arg;
            box_vc_tail(ir, arg, under, rets, prim_only);
        }
        _ => {
            if let Some(x) = unboxed_vc_class(&ir.exprs, rets, under, id, !prim_only)
                .or_else(|| carrier_field_value_class(ir, under, id))
            {
                if ir.has_external_value_class_name(x) {
                    return;
                }
                let prim = under
                    .get(&x)
                    .map(|u| !is_ref(&erase(u, under)))
                    .unwrap_or(false);
                if !prim_only || prim {
                    box_wrap(ir, id, x);
                }
            }
        }
    }
}

/// The value class an expr produces UNBOXED (a `constructor-impl` result, or a local call
/// whose return type is a non-null value class), if any.
fn unboxed_vc_class(
    exprs: &[IrExpr],
    rets: &[Ty],
    under: &Under,
    id: ExprId,
    calls: bool,
) -> Option<TypeName> {
    match &exprs[id as usize] {
        IrExpr::Call {
            callee: call_callee,
            ..
        } if let Callee::Static { owner, name, .. } = &**call_callee
            && name == "constructor-impl" =>
        {
            value_class_name(*owner, under)
        }
        // A local call returning an unboxed value class — only considered when `calls` is set (the
        // `Any`-return case); the lambda case must NOT box these (they already satisfy `Object`).
        IrExpr::Call { callee, .. } if calls && callee.source_function().is_some() => match rets
            .get(
                callee
                    .source_function()
                    .expect("guarded same-file function call") as usize,
            )
            .map(|ty| ty.kind())
        {
            Some(TyKind::Obj(fq_name, _)) if under.contains_key(&fq_name) => Some(fq_name),
            _ => None,
        },
        IrExpr::Block { value: Some(v), .. } => unboxed_vc_class(exprs, rets, under, *v, calls),
        IrExpr::NotNullAssert { operand, .. } if calls => {
            unboxed_vc_class(exprs, rets, under, *operand, calls)
        }
        _ => None,
    }
}

/// A field load whose logical type is a value class. An explicit backing field stores that class's
/// carrier, so a consumer that wants a reference (`fun f(): Any = holder.stamp`) boxes it.
fn carrier_field_value_class(ir: &IrFile, under: &Under, id: ExprId) -> Option<TypeName> {
    match &ir.exprs[id as usize] {
        IrExpr::GetField { .. } | IrExpr::GetStatic(_) => ir
            .logical_type(id)
            .and_then(|ty| ty.non_null().obj_internal())
            .filter(|name| under.contains_key(name)),
        _ => None,
    }
}

/// Whether the lambda `impl_fn` was SAM-converted to a method whose DECLARED return is the very value
/// class the lambda declares — in which case the JVM return is that class's erased underlying and the
/// body's tail already produces it.
pub(super) fn sam_declares_vc_return(
    ir: &IrFile,
    orig_rets: &[Ty],
    impl_fn: u32,
    under: &Under,
) -> bool {
    let Some(x) = orig_rets
        .get(impl_fn as usize)
        .and_then(|t| t.non_null().obj_internal())
        .filter(|fq| under.contains_key(fq))
    else {
        return false;
    };
    ir.lambda_sam_signature
        .get(&impl_fn)
        .is_some_and(|(_, ret)| ret.non_null().obj_internal() == Some(x))
}

/// The lifted lambda implementations whose result leaves `FunctionN.invoke` as `Object` and
/// therefore needs tail boxing when returning a value class.
pub(super) fn lambda_tails_to_box(
    ir: &IrFile,
    orig_rets: &[Ty],
    callable_under: &Under,
) -> Vec<(u32, ExprId)> {
    let mut lambda_impls = Vec::new();
    for e in &ir.exprs {
        if let IrExpr::Lambda { impl_fn, .. } = e {
            // A lambda SAM-converted to a method that DECLARES this very value class as its return is
            // exempt from ALL of the tail boxing below. A spliced inline body is never boxed here:
            // it keeps the representation its own type gives it, and the consumer of its value
            // adapts it.
            if sam_declares_vc_return(ir, orig_rets, *impl_fn, callable_under) {
                continue;
            }
            if let Some(body) = ir.functions.get(*impl_fn as usize).and_then(|f| f.body) {
                lambda_impls.push((*impl_fn, body));
            }
        }
    }
    lambda_impls
}
