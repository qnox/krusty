//! A function declared to return a reference supertype of a value class (`Any`, `Any?`, or an
//! interface a value class implements) hands each returned value to its caller through a reference
//! slot. That return is the same representation boundary as an `Any` parameter or local: kotlinc
//! coerces the returned value from its own representation to the declared return type, so a
//! carrier is boxed and a value that already is the box (a generic call substituted with the value
//! class) is returned as it is.

use super::{record_value_boundary, BoxOp, CarrierUnboxes, FieldGetters, ReprInputs, Under};
use krusty::backend::BackendClassifierSource;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{for_each_child, ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::types::{Ty, TypeName};

/// The declarations whose returns cross this boundary, with the pre-erasure facts the
/// representation of each returned value is read from.
pub(super) struct ReferenceReturns<'a> {
    pub(super) rets: &'a [Ty],
    pub(super) fields: &'a [Vec<Ty>],
    pub(super) slot_types: &'a [HashMap<u32, Ty>],
    pub(super) under: &'a Under,
    pub(super) field_getters: &'a FieldGetters,
    pub(super) carrier_unboxes: &'a CarrierUnboxes,
    /// Every reference supertype of a known value class, including indirect interfaces.
    pub(super) value_class_reference_supertypes: &'a HashSet<TypeName>,
    /// Value-class members; those not lowered to static carrier functions are synthesized wrappers
    /// whose bodies run on the box and keep their own returns.
    pub(super) value_members: &'a HashSet<u32>,
    /// The value-class members realized as statics over the carrier.
    pub(super) static_members: &'a HashSet<u32>,
}

/// The transitive semantic supertypes of every value class known to this compilation. The backend
/// handoff already froze direct classifier relationships, so this is an identity traversal over
/// the common class model, not a provider lookup or a reconstruction from JVM names.
pub(super) fn value_class_reference_supertypes(
    classifiers: &dyn BackendClassifierSource,
    value_classes: &Under,
) -> HashSet<TypeName> {
    let mut pending = value_classes
        .keys()
        .filter_map(|classifier| classifiers.classifier(*classifier))
        .flat_map(|facts| facts.supertypes.to_vec())
        .collect::<Vec<_>>();
    let mut supertypes = HashSet::default();
    while let Some(classifier) = pending.pop() {
        if !supertypes.insert(classifier) {
            continue;
        }
        if let Some(facts) = classifiers.classifier(classifier) {
            pending.extend(facts.supertypes.iter().copied());
        }
    }
    supertypes
}

/// Whether a cast or implicit coercion of a boxed `value_class` is an upcast: a conversion
/// to `Any` or to one of the class's transitive semantic supertypes, the same identity traversal
/// over the frozen class model as [`value_class_reference_supertypes`]. kotlinc emits no
/// `checkcast` for it; `as?`, `is` and a downcast keep their instruction.
pub(super) fn is_upcast(
    classifiers: &dyn BackendClassifierSource,
    op: IrTypeOp,
    type_operand: &Ty,
    value_class: TypeName,
) -> bool {
    let Some(target) = type_operand.non_null().obj_internal() else {
        return false;
    };
    if !matches!(
        op,
        IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion
    ) {
        return false;
    }
    if target == krusty::types::wk::any() {
        return true;
    }
    let mut pending = classifiers
        .classifier(value_class)
        .map(|facts| facts.supertypes.to_vec())
        .unwrap_or_default();
    let mut seen = HashSet::default();
    while let Some(classifier) = pending.pop() {
        if classifier == target {
            return true;
        }
        if seen.insert(classifier) {
            if let Some(facts) = classifiers.classifier(classifier) {
                pending.extend(facts.supertypes.iter().copied());
            }
        }
    }
    false
}

/// Record value-class boxing for a checked `ImplicitCoercion` to a reference supertype
/// (`X` -> `Any`, an interface, or an erased type parameter), and return whether the outer
/// coercion is an upcast kotlinc elides once `box-impl` has run.
pub(super) fn record_implicit_supertype_coercion(
    ops: &mut Vec<(ExprId, BoxOp)>,
    classifiers: &dyn BackendClassifierSource,
    exprs: &[IrExpr],
    repr_ctx: &super::ReprCtx<'_>,
    arg: ExprId,
    type_operand: Ty,
    under: &Under,
) -> bool {
    let before = ops.len();
    record_value_boundary(ops, exprs, repr_ctx, arg, type_operand, under);
    ops.len() > before
        && matches!(
            repr_ctx.repr(arg),
            super::Repr::Unboxed(value_class)
                if is_upcast(
                    classifiers,
                    IrTypeOp::ImplicitCoercion,
                    &type_operand,
                    value_class,
                )
        )
}

/// Record, for every function declared to return `Any` or a value-class interface, the boundary
/// from each value it returns to that declared result. A lambda implementation declared so is one
/// of them: its erased `invoke` result is the same reference slot.
pub(super) fn record_reference_returns(
    ops: &mut Vec<(ExprId, BoxOp)>,
    ir: &IrFile,
    returns: &ReferenceReturns<'_>,
) {
    for (fid, function) in ir.functions.iter().enumerate() {
        let result = returns.rets[fid];
        let reference_supertype = result.non_null().obj_internal().is_some_and(|classifier| {
            classifier == krusty::types::wk::any()
                || returns
                    .value_class_reference_supertypes
                    .contains(&classifier)
        });
        let (Some(body), true) = (function.body, reference_supertype) else {
            continue;
        };
        if returns.value_members.contains(&(fid as u32))
            && !returns.static_members.contains(&(fid as u32))
        {
            continue;
        }
        let repr_ctx = ReprInputs {
            rets: returns.rets,
            fields: returns.fields,
            slots: &returns.slot_types[fid],
            under: returns.under,
            field_getters: returns.field_getters,
            carrier_unboxes: returns.carrier_unboxes,
        }
        .over(ir);
        let mut returned = Vec::new();
        collect_returned_values(&ir.exprs, body, &mut returned);
        for value in returned {
            record_value_boundary(ops, &ir.exprs, &repr_ctx, value, result, returns.under);
        }
    }
}

/// Every value a `return` of this function hands back, a guard clause as much as the tail. A
/// lambda's returns belong to the lambda; only its captures are evaluated here.
pub(super) fn collect_returned_values(exprs: &[IrExpr], id: ExprId, out: &mut Vec<ExprId>) {
    match &exprs[id as usize] {
        IrExpr::Return(Some(value)) => {
            collect_returned_values(exprs, *value, out);
            out.push(*value);
        }
        IrExpr::Lambda { captures, .. } => {
            for &capture in captures {
                collect_returned_values(exprs, capture, out);
            }
        }
        _ => for_each_child(exprs, id, &mut |child| {
            collect_returned_values(exprs, child, out)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::is_upcast;
    use krusty::backend::{BackendClassifierFact, BackendClassifierSource};
    use krusty::fx_hash::HashMap;
    use krusty::ir::IrTypeOp;
    use krusty::libraries::{ClassifierAccess, TypeKind};
    use krusty::types::{type_name, wk, Ty, TypeName};
    use std::sync::Arc;

    #[derive(Default)]
    struct Facts(HashMap<TypeName, Arc<BackendClassifierFact>>);

    impl BackendClassifierSource for Facts {
        fn classifier(&self, classifier: TypeName) -> Option<Arc<BackendClassifierFact>> {
            self.0.get(&classifier).cloned()
        }
    }

    fn fact(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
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
            own_type_parameter_names: Box::default(),
            own_type_parameter_keys: Box::default(),
            supertype_templates: Box::default(),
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
    fn implicit_coercion_is_upcast_only_for_any_and_transitive_supertypes() {
        let vc = type_name("Z");
        let direct = type_name("Direct");
        let indirect = type_name("Indirect");
        let unrelated = type_name("Unrelated");
        let mut facts = Facts::default();
        facts.0.insert(direct, fact(&[indirect]));
        facts.0.insert(vc, fact(&[direct]));

        assert!(is_upcast(
            &facts,
            IrTypeOp::ImplicitCoercion,
            &Ty::obj_name(wk::any()),
            vc,
        ));
        assert!(is_upcast(
            &facts,
            IrTypeOp::ImplicitCoercion,
            &Ty::nullable(Ty::obj_name(direct)),
            vc,
        ));
        assert!(is_upcast(
            &facts,
            IrTypeOp::ImplicitCoercion,
            &Ty::obj_name(indirect),
            vc,
        ));
        assert!(!is_upcast(
            &facts,
            IrTypeOp::ImplicitCoercion,
            &Ty::obj_name(unrelated),
            vc,
        ));
        assert!(!is_upcast(
            &facts,
            IrTypeOp::SafeCast,
            &Ty::obj_name(direct),
            vc,
        ));
        assert!(!is_upcast(
            &facts,
            IrTypeOp::InstanceOf,
            &Ty::obj_name(direct),
            vc,
        ));
    }
}
