//! Cast, safe-cast, and `is` boundaries over value classes.
//!
//! Written casts (`as X`, `as I`, `as Any`) that change neither runtime representation nor nullability
//! beyond what the value-class boundary already carries are stripped so bytecode matches `kotlinc`:
//!   * An unboxed value class cast to itself (`x as X`) or upcast (`x as I`, boxed first) needs no
//!     `checkcast` or non-null check.
//!   * A boxed value class written-cast to itself (`x as X`) or upcast (`x as I`, `x as Any`)
//!     likewise keeps its existing box without emitting a redundant `checkNotNull` / `checkcast`.
//!   * Cross-value-class casts (`a: A as B`), safe casts (`as?`), `is` checks, and downcasts keep
//!     their type operations over a boxed operand.

use super::{erase, is_ref, nullable_is_boxed, reference_returns, BoxOp, Repr, ReprCtx, Under};
use krusty::backend::BackendClassifierSource;
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::types::Ty;

/// Read-only context needed to record value-class type-operation rewrites for one body.
pub(super) struct Context<'a> {
    pub(super) ir: &'a IrFile,
    pub(super) classifiers: &'a dyn BackendClassifierSource,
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
        classifiers,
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
        ..
    } = &ir.exprs[id as usize]
    else {
        return;
    };
    let target_vc = type_operand
        .non_null()
        .obj_internal()
        .filter(|fq| under.contains_key(fq));
    let cast_or_non_null = matches!(op, IrTypeOp::Cast | IrTypeOp::CastNonNull);
    match repr.repr(*arg) {
        Repr::Unboxed(x) => {
            let to_self = target_vc == Some(x);
            if to_self && cast_or_non_null && !unbox_receiver_casts.contains(&id) {
                // A cast feeding `unbox-impl` (`Result` lambda parameter) stays: its operand is
                // statically typed unboxed while holding the box, so `unbox-impl` needs it to verify.
                outcomes.strip.push((id, *arg));
            } else if (!to_self && is_ref(type_operand))
                || (to_self && matches!(op, IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf))
            {
                outcomes.ops.push((*arg, repr.box_op(*arg, x)));
                if ir.written_casts.contains(&id)
                    && reference_returns::is_upcast(classifiers, *op, type_operand, x)
                {
                    outcomes.strip.push((id, *arg));
                }
            }
        }
        Repr::Boxed(x) => {
            if ir.written_casts.contains(&id)
                && cast_or_non_null
                && (target_vc == Some(x)
                    || reference_returns::is_upcast(classifiers, *op, type_operand, x))
            {
                outcomes.strip.push((id, *arg));
            }
        }
        Repr::NotVc => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::backend::BackendClassifierFact;
    use krusty::fx_hash::HashMap;
    use krusty::libraries::{ClassifierAccess, TypeKind};
    use krusty::types::{type_name, wk, TypeName};
    use std::sync::Arc;

    #[derive(Default)]
    struct TestClassifiers(HashMap<TypeName, Arc<BackendClassifierFact>>);

    impl BackendClassifierSource for TestClassifiers {
        fn classifier(&self, fq_name: TypeName) -> Option<Arc<BackendClassifierFact>> {
            self.0.get(&fq_name).cloned()
        }
    }

    fn iface_fact(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
        Arc::new(BackendClassifierFact {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            access: ClassifierAccess::Public,
            is_kotlin: true,
            mapped_builtin: false,
            source: true,
            outer_instance: None,
            kind: TypeKind::Interface,
            is_abstract: true,
            is_extensible: true,
            supertypes: supertypes.into(),
            annotations: Box::new([]),
            own_type_parameter_count: 0,
            type_param_variances: Box::new([]),
            value_underlying: None,
            value_declaration: None,
            role: None,
            companion: None,
            enum_entries_accessor: None,
            creator_field_type: None,
            annotation_constructor: None,
        })
    }

    #[test]
    fn written_self_cast_and_upcast_over_boxed_value_class_are_stripped() {
        let ic = type_name("test/IC");
        let iface = type_name("test/I");
        let other_vc = type_name("test/OtherVc");
        let wrapper = type_name("test/Wrapper");
        let mut under = Under::default();
        under.insert(ic, Ty::obj_name(iface));
        under.insert(other_vc, Ty::Int);
        let mut classifiers = TestClassifiers::default();
        classifiers.0.insert(ic, iface_fact(&[iface]));

        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        // A value class with a reference underlying is boxed only when forced (e.g. generic/suspend).
        ir.set_physical_type(arg, Ty::obj_name(ic));

        let self_cast = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(ic),
        ));
        ir.written_casts.insert(self_cast);
        let upcast_iface = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(iface),
        ));
        ir.written_casts.insert(upcast_iface);
        let upcast_any = ir.add_expr(IrExpr::type_op(
            IrTypeOp::CastNonNull,
            arg,
            Ty::obj_name(wk::any()),
        ));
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
        let implicit_self = ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, arg, Ty::obj_name(ic)));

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
            classifiers: &classifiers,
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
            downcast,
            cross_vc,
            implicit_self,
        ] {
            record(&context, expr, &mut outcomes);
        }

        assert_eq!(
            strip,
            vec![(self_cast, arg), (upcast_iface, arg), (upcast_any, arg)]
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
        let classifiers = TestClassifiers::default();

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
            classifiers: &classifiers,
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
