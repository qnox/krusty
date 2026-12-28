//! Cast, safe-cast, and `is` boundaries over value classes.
//!
//! Written casts (`as X`, `as I`, `as Any`) that change neither runtime representation nor nullability
//! beyond what the value-class boundary already carries are stripped so bytecode matches `kotlinc`:
//!   * An unboxed value class cast to itself (`x as X`) or upcast (`x as I`, boxed first) needs no
//!     `checkcast` or non-null check.
//!   * A boxed value class written-cast to itself (`x as X`) or upcast (`x as I`, `x as Any`)
//!     likewise keeps its existing box without emitting a redundant `checkNotNull` / `checkcast`.
//!   * A value class upcast and then cast back to itself (`x as Any as X`) is its box.
//!   * Cross-value-class casts (`a: A as B`), safe casts (`as?`), `is` checks, and downcasts keep
//!     their type operations over a boxed operand.

use super::{erase, is_ref, nullable_is_boxed, BoxOp, Repr, ReprCtx, Under};
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::kotlin_version::Quirk;
use krusty::types::{Ty, TypeName};

/// Read-only context needed to record value-class type-operation rewrites for one body.
pub(super) struct Context<'a> {
    pub(super) ir: &'a IrFile,
    pub(super) repr: &'a ReprCtx<'a>,
    pub(super) under: &'a Under,
    pub(super) unbox_receiver_casts: &'a HashSet<ExprId>,
}

/// Accumulated boundary rewrites produced while inspecting one expression.
pub(super) struct Outcomes<'a> {
    pub(super) ops: &'a mut Vec<(ExprId, BoxOp)>,
    pub(super) strip: &'a mut Vec<(ExprId, ExprId)>,
    pub(super) retarget: &'a mut Vec<(ExprId, Ty)>,
}

/// Record boxing, stripping, and nullable-carrier retargeting for a `TypeOp` expression `id`.
pub(super) fn record(context: &Context<'_>, id: ExprId, outcomes: &mut Outcomes<'_>) {
    let Context {
        ir,
        repr,
        under,
        unbox_receiver_casts,
    } = *context;
    let IrExpr::TypeOp {
        op:
            op @ (IrTypeOp::Cast
            | IrTypeOp::CastNonNull
            | IrTypeOp::SafeCast
            | IrTypeOp::InstanceOf
            | IrTypeOp::NotInstanceOf),
        arg,
        type_operand,
        upcast,
        ..
    } = &ir.exprs[id as usize]
    else {
        return;
    };
    // The checker decided whether the written cast's class check holds statically.
    let statically_satisfied = *upcast && ir.written_casts.contains(&id);
    let target_vc = type_operand
        .non_null()
        .obj_internal()
        .filter(|fq| under.contains_key(fq));
    let cast_or_non_null = matches!(op, IrTypeOp::Cast | IrTypeOp::CastNonNull);
    // kotlinc keeps no null check on a nullable box cast to a non-null supertype, or back from one
    // ([`Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull`]); fixed, the cast keeps the
    // check that rejects a `null`.
    let drops_null_check = |operand_nullable: bool| {
        type_operand.is_nullable()
            || !operand_nullable
            || ir
                .reference
                .has(Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull)
    };
    match repr.repr(*arg) {
        Repr::Unboxed(x) => {
            let to_self = target_vc == Some(x);
            if to_self && cast_or_non_null && !unbox_receiver_casts.contains(&id) {
                // A cast feeding `unbox-impl` (`Result` lambda parameter) stays: its operand is
                // statically typed unboxed while holding the box, so `unbox-impl` needs it to verify.
                outcomes.strip.push((id, *arg));
            } else if (!to_self && is_ref(type_operand))
                // `is T` on an unboxed value class always tests the box, never its carrier.
                || matches!(op, IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf)
            {
                outcomes.ops.push((*arg, repr.box_op(*arg, x)));
                if statically_satisfied && cast_or_non_null {
                    outcomes.strip.push((id, *arg));
                }
            }
        }
        Repr::Boxed(_) => {
            if statically_satisfied
                && cast_or_non_null
                && drops_null_check(is_nullable_value(ir, *arg))
            {
                outcomes.strip.push((id, *arg));
            }
        }
        Repr::NotVc => {
            if cast_or_non_null && ir.written_casts.contains(&id) {
                if let Some(upcast) = upcast_value_class(ir, repr, *arg) {
                    if target_vc == Some(upcast.class) && drops_null_check(upcast.nullable) {
                        outcomes.strip.push((id, *arg));
                    }
                }
            }
        }
    }
    if let Some(fq) = target_vc.filter(|fq| {
        cast_or_non_null
            && type_operand.is_nullable()
            && !nullable_is_boxed(*fq, under)
            && !matches!(repr.repr(id), Repr::Boxed(boxed) if boxed == *fq)
    }) {
        outcomes.retarget.push((id, erase(&under[&fq], under)));
    }
}

fn is_nullable_value(ir: &IrFile, id: ExprId) -> bool {
    ir.logical_type(id).is_some_and(|ty| ty.is_nullable())
}

/// A value-class value beneath written upcasts.
struct UpcastValue {
    class: TypeName,
    /// Whether a `null` can come out of the upcasts: the value and every one of them allow it.
    nullable: bool,
}

/// The value class of the value beneath the written upcasts `id` starts with. Those casts are only
/// a box, so a cast back to that class has no class left to check.
fn upcast_value_class(ir: &IrFile, repr: &ReprCtx<'_>, id: ExprId) -> Option<UpcastValue> {
    let IrExpr::TypeOp {
        op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
        arg,
        type_operand,
        upcast: true,
        ..
    } = &ir.exprs[id as usize]
    else {
        return None;
    };
    if !ir.written_casts.contains(&id) {
        return None;
    }
    let value = match repr.repr(*arg) {
        Repr::Unboxed(class) | Repr::Boxed(class) => UpcastValue {
            class,
            nullable: is_nullable_value(ir, *arg),
        },
        Repr::NotVc => upcast_value_class(ir, repr, *arg)?,
    };
    Some(UpcastValue {
        nullable: value.nullable && type_operand.is_nullable(),
        ..value
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fx_hash::HashMap;
    use krusty::types::{type_name, wk};

    #[test]
    fn written_self_cast_and_upcast_over_boxed_value_class_are_stripped() {
        let ic = type_name("test/IC");
        let iface = type_name("test/I");
        let other_vc = type_name("test/OtherVc");
        let wrapper = type_name("test/Wrapper");
        let mut under = Under::default();
        under.insert(ic, Ty::obj_name(iface));
        under.insert(other_vc, Ty::Int);

        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        // A value class with a reference underlying is boxed only when forced (e.g. generic/suspend).
        ir.set_physical_type(arg, Ty::obj_name(ic));

        let self_cast = ir.add_expr(
            IrExpr::type_op(IrTypeOp::CastNonNull, arg, Ty::obj_name(ic)).with_upcast(true),
        );
        ir.written_casts.insert(self_cast);
        let upcast_iface = ir.add_expr(
            IrExpr::type_op(IrTypeOp::CastNonNull, arg, Ty::obj_name(iface)).with_upcast(true),
        );
        ir.written_casts.insert(upcast_iface);
        let upcast_any = ir.add_expr(
            IrExpr::type_op(IrTypeOp::CastNonNull, arg, Ty::obj_name(wk::any())).with_upcast(true),
        );
        ir.written_casts.insert(upcast_any);
        let downcast = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(wrapper),
        ));
        ir.written_casts.insert(downcast);
        let cross_vc = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(other_vc),
        ));
        ir.written_casts.insert(cross_vc);
        // The upcast is only the box, so the cast back has nothing left to check.
        let back = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            upcast_any,
            Ty::obj_name(ic),
        ));
        ir.written_casts.insert(back);
        let implicit_self = ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, arg, Ty::obj_name(ic)));
        // A written cast the checker did not prove (a nullable operand over `Any`) keeps its check.
        let unproven_any = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(wk::any()),
        ));
        ir.written_casts.insert(unproven_any);

        let slots = HashMap::default();
        let fields = Vec::new();
        let rets = Vec::new();
        let field_getters = HashMap::default();
        let carrier_unboxes = HashMap::default();
        let repr_ctx = ReprCtx {
            exprs: &ir.exprs,
            funcs: &ir.functions,
            rets: &rets,
            fields: &fields,
            slots: &slots,
            under: &under,
            types: super::super::call_results::CallTypes::of(&ir),
            physical: ir.node_types(),
            field_getters: &field_getters,
            carrier_unboxes: &carrier_unboxes,
        };
        let unbox_receiver_casts = HashSet::default();
        let context = Context {
            ir: &ir,
            repr: &repr_ctx,
            under: &under,
            unbox_receiver_casts: &unbox_receiver_casts,
        };
        let mut ops = Vec::new();
        let mut strip = Vec::new();
        let mut retarget = Vec::new();
        let mut outcomes = Outcomes {
            ops: &mut ops,
            strip: &mut strip,
            retarget: &mut retarget,
        };
        for expr in [
            self_cast,
            upcast_iface,
            upcast_any,
            back,
            downcast,
            cross_vc,
            implicit_self,
            unproven_any,
        ] {
            record(&context, expr, &mut outcomes);
        }

        assert_eq!(
            strip,
            vec![
                (self_cast, arg),
                (upcast_iface, arg),
                (upcast_any, arg),
                (back, upcast_any)
            ]
        );
        assert!(ops.is_empty());
        assert!(retarget.is_empty());
    }

    #[test]
    fn unboxed_cross_value_class_cast_boxes_instead_of_stripping() {
        let vc_a = type_name("test/A");
        let vc_b = type_name("test/B");
        let mut under = Under::default();
        under.insert(vc_a, Ty::Int);
        under.insert(vc_b, Ty::Int);

        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        let cast = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(vc_b),
        ));
        ir.written_casts.insert(cast);

        let mut slots = HashMap::default();
        slots.insert(0, Ty::obj_name(vc_a));
        let fields = Vec::new();
        let rets = Vec::new();
        let field_getters = HashMap::default();
        let carrier_unboxes = HashMap::default();
        let repr_ctx = ReprCtx {
            exprs: &ir.exprs,
            funcs: &ir.functions,
            rets: &rets,
            fields: &fields,
            slots: &slots,
            under: &under,
            types: super::super::call_results::CallTypes::of(&ir),
            physical: ir.node_types(),
            field_getters: &field_getters,
            carrier_unboxes: &carrier_unboxes,
        };
        let unbox_receiver_casts = HashSet::default();
        let context = Context {
            ir: &ir,
            repr: &repr_ctx,
            under: &under,
            unbox_receiver_casts: &unbox_receiver_casts,
        };
        let mut ops = Vec::new();
        let mut strip = Vec::new();
        let mut retarget = Vec::new();
        let mut outcomes = Outcomes {
            ops: &mut ops,
            strip: &mut strip,
            retarget: &mut retarget,
        };

        record(&context, cast, &mut outcomes);

        assert!(strip.is_empty());
        assert_eq!(ops, vec![(arg, BoxOp::Box(vc_a))]);
    }
}
