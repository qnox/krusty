//! What a runtime cast to a type parameter checks.

use super::erased_upper_bound;
use crate::types::{Ty, TyKind};

/// What a runtime cast to `target` checks when `target` is a type parameter: its erasure, the one
/// recorded fact [`erased_upper_bound`] computes for the parameter's first bound, followed through
/// a definitely-non-null form or an intersection. `None` for any other target (checked as
/// written), for a parameter that erases to `Any?` (nothing to check) and for a reified parameter
/// (`reified` answers for it), which is specialized at its inline site. The bound keeps its own
/// nullability, so `T : CharSequence?` admits `null` although the bare `T` does not say so.
pub fn cast_erasure(target: Ty, reified: impl Fn(Ty) -> bool) -> Option<Ty> {
    let mut parameter = target.non_null();
    while let TyKind::DefinitelyNotNull(inner) = parameter.kind() {
        parameter = inner.non_null();
    }
    let (TyKind::TyParam(_, bound) | TyKind::Var(_, bound)) = parameter.kind() else {
        return None;
    };
    if reified(parameter) {
        return None;
    }
    let first = match bound.non_null().kind() {
        TyKind::Intersection(parts) => *parts.as_slice().first()?,
        _ => bound,
    };
    let erased = erased_upper_bound(&[(first, false)])?;
    (erased.non_null() != Ty::obj("kotlin/Any")).then_some(erased)
}

#[cfg(test)]
mod tests {
    use super::cast_erasure;
    use crate::types::Ty;

    fn any() -> Ty {
        Ty::nullable(Ty::obj("kotlin/Any"))
    }

    /// A cast to a parameter checks its first bound's class, keeps the bound's nullability, checks
    /// nothing for an unbounded or reified parameter, and reads a non-parameter as written.
    #[test]
    fn a_cast_to_a_parameter_checks_its_erased_first_bound() {
        let bound = Ty::obj("kotlin/CharSequence");
        let parameter = Ty::ty_param("T", bound);
        assert_eq!(cast_erasure(parameter, |_| false), Some(bound));
        assert_eq!(cast_erasure(parameter, |_| true), None);
        let nullable = Ty::ty_param("N", Ty::nullable(bound));
        assert_eq!(cast_erasure(nullable, |_| false), Some(Ty::nullable(bound)));
        assert_eq!(cast_erasure(Ty::String, |_| false), None);
        assert_eq!(cast_erasure(Ty::ty_param("U", any()), |_| false), None);
    }
}
