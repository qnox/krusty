//! Whether a `when` subject and a condition value can be compared with Kotlin equality.

use super::*;
use crate::types::TyKind;

impl Checker<'_> {
    /// Are two reference types comparable as `when`-subject value arms? A `when (s) { A -> … }` over a
    /// sealed subject `s: S` matches the *object* `A` (a subtype of `S`) by `==` — valid in Kotlin
    /// whenever one operand's type is a subtype of the other (the comparison can be non-trivially true).
    /// A primitive or `String` operand takes part as its own Kotlin classifier (`kotlin/Int` declares
    /// `Number` and `Comparable<Int>`): `when (x: Any) { 1 -> … }` compares an `Int` with the `Any`
    /// subject, and the comparison can be non-trivially true for exactly the same subtype reason. How
    /// a target boxes the value is its own representation, never a semantic supertype.
    pub(super) fn when_objs_comparable(&self, st: Ty, ct: Ty) -> bool {
        // `Unit` is not a reference type in the checked model, but `Unit -> …` compares the
        // `kotlin/Unit` object with the subject like any other object arm.
        let as_classifier = |ty: Ty| match ty.kind() {
            TyKind::Unit => Ty::obj_name(crate::types::wk::unit()),
            _ => ty,
        };
        match (as_classifier(st).kind(), as_classifier(ct).kind()) {
            (TyKind::Obj(a, _), TyKind::Obj(b, _)) => {
                self.obj_name_is_subtype(a, b) || self.obj_name_is_subtype(b, a)
            }
            _ => false,
        }
    }

    /// The types whose values a `when` subject or condition of type `ty` has: every upper bound
    /// of a type parameter, followed through the parameters those bounds name and nullable when
    /// the occurrence or a bound along the way is. Every other type is itself.
    pub(super) fn when_subject_bounds(&self, ty: Ty) -> Vec<Ty> {
        let mut bounds = Vec::new();
        self.collect_when_subject_bounds(ty, &mut Vec::new(), &mut bounds);
        bounds
    }

    fn collect_when_subject_bounds(&self, ty: Ty, visiting: &mut Vec<Ty>, bounds: &mut Vec<Ty>) {
        match ty.kind() {
            TyKind::DefinitelyNotNull(inner) => {
                let start = bounds.len();
                self.collect_when_subject_bounds(inner, visiting, bounds);
                for bound in &mut bounds[start..] {
                    *bound = bound.definitely_non_null();
                }
            }
            TyKind::Nullable(inner) if inner.is_ty_param() => {
                let start = bounds.len();
                self.collect_when_subject_bounds(inner, visiting, bounds);
                for bound in &mut bounds[start..] {
                    *bound = Ty::nullable(*bound);
                }
            }
            TyKind::TyParam(identity, first) | TyKind::Var(identity, first) => {
                // A cycle of parameters is already diagnosed; it names no further bound.
                if visiting.contains(&ty) {
                    return;
                }
                visiting.push(ty);
                let mut declared = self.declared_tparam_bounds(identity.as_str());
                if declared.is_empty() {
                    declared.push(first);
                }
                // `T & Any` is spelled as `T` over its narrowed first bound.
                let narrowed =
                    !first.upper_bound_admits_null() && declared[0].upper_bound_admits_null();
                let start = bounds.len();
                for bound in declared {
                    self.collect_when_subject_bounds(bound, visiting, bounds);
                }
                if narrowed {
                    for bound in &mut bounds[start..] {
                        *bound = bound.definitely_non_null();
                    }
                }
                visiting.pop();
            }
            _ => bounds.push(ty),
        }
    }

    /// Whether subject and condition values can be compared with Kotlin equality. A value of a
    /// type parameter has all of its bounds, so a builtin scalar or `String` must be comparable
    /// with every one of them. Any other classifier need only be comparable with one: kotlinc
    /// accepts an object that implements just some of the interfaces bounding the parameter.
    /// Two numbers are promoted to a common type only when neither is read through a parameter.
    pub(super) fn when_values_comparable(&self, subject: Ty, condition: Ty) -> bool {
        let conditions = self.when_subject_bounds(condition);
        let subjects = self.when_subject_bounds(subject);
        let through_bounds = conditions != [condition] || subjects != [subject];
        let builtin = conditions.iter().any(|condition| {
            let condition = condition.non_null();
            condition.is_builtin_scalar() || condition == Ty::String
        });
        let comparable = |subject: &Ty| {
            let subject = subject.non_null();
            conditions.iter().any(|condition| {
                let condition = condition.non_null();
                subject == condition
                    || (!through_bounds && Ty::promote(subject, condition).is_some())
                    || self.when_objs_comparable(subject, condition)
            })
        };
        if builtin {
            subjects.iter().all(comparable)
        } else {
            subjects.iter().any(comparable)
        }
    }
}
