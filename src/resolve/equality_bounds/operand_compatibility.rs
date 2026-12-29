//! Whether two operand types of `==` may denote the same runtime value.

use super::super::Ty;
use crate::types::TyKind;

pub(in crate::resolve) fn equality_types_compatible(
    oracle: &dyn crate::assignable::TypeOracle,
    left: Ty,
    right: Ty,
) -> bool {
    let context = crate::assignable::TyCtx::new();
    let erased_classifier = |ty: Ty| match ty.non_null().kind() {
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Some(Ty::obj_name(name)),
        TyKind::Obj(name, _) => Some(Ty::obj_name(name)),
        _ => None,
    };
    crate::assignable::is_assignable(&context, oracle, left, right)
        || crate::assignable::is_assignable(&context, oracle, right, left)
        // Two closed classifier types need a subtype relation, but a type parameter denotes an
        // unknown member of its upper-bound domain. Equality with a concrete inhabitant of that
        // domain is valid (`<T : Comparable<Double>> T == Double`); the runtime types can coincide.
        || left.ty_param_bound().is_some_and(|bound| {
            crate::assignable::is_assignable(&context, oracle, right, bound)
        })
        || right.ty_param_bound().is_some_and(|bound| {
            crate::assignable::is_assignable(&context, oracle, left, bound)
        })
        // Equality dispatches through `equals(Any?)`; an explicit generic-interface view does not
        // make its erased runtime domain disjoint. `Double == (0.0F as Comparable<Float>)` is
        // therefore a valid (false) comparison even though `Double` implements
        // `Comparable<Double>`, not `Comparable<Float>`. Preserve strict rejection for unrelated
        // closed classifiers by still requiring a subtype relation after erasing only arguments.
        || erased_classifier(left).zip(erased_classifier(right)).is_some_and(
            |(left, right)| {
                crate::assignable::is_assignable(&context, oracle, left, right)
                    || crate::assignable::is_assignable(&context, oracle, right, left)
            },
        )
}
