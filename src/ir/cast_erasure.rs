//! What a runtime cast to a type parameter checks.

use super::erased_upper_bound;
use crate::fir::ResolvedTypeParameterBound;
use crate::types::{Ty, TyKind, TyParamName, TypeName};

/// What a runtime cast to `target` checks when `target` is a type parameter: its erasure,
/// [`erased_upper_bound`] over the parameter's declared bounds (`bounds_of`, in declaration order,
/// given the parameter's name and type, each with whether `is_interface` says its
/// classifier is one), followed through a definitely-non-null form. A parameter `bounds_of` does not know erases through the bound its
/// type carries, an intersection read part by part. `None` for any other target (checked as
/// written) and for a reified parameter (`reified` answers for it), which is specialized at its
/// inline site. A safe cast still needs a concrete guard for a parameter that erases to `Any?`.
/// The bound keeps its own nullability: `T : CharSequence?` admits `null` even in a cast to bare `T`.
pub fn cast_erasure<E>(
    target: Ty,
    safe_cast: bool,
    reified: impl Fn(Ty) -> bool,
    bounds_of: impl Fn(TyParamName, Ty) -> Option<Vec<Ty>>,
    is_interface: impl Fn(TypeName) -> Result<bool, E>,
) -> Result<Option<Ty>, E> {
    let mut parameter = target.non_null();
    while let TyKind::DefinitelyNotNull(inner) = parameter.kind() {
        parameter = inner.non_null();
    }
    let (TyKind::TyParam(name, bound) | TyKind::Var(name, bound)) = parameter.kind() else {
        return Ok(None);
    };
    if reified(parameter) {
        return Ok(None);
    }
    let declared = bounds_of(name, parameter).unwrap_or_else(|| match bound.non_null().kind() {
        TyKind::Intersection(parts) => parts.as_slice().to_vec(),
        _ => vec![bound],
    });
    let mut bounds = Vec::with_capacity(declared.len());
    for ty in declared {
        let mut failure = None;
        let interface = ResolvedTypeParameterBound::is_interface_type(ty, |owner| {
            is_interface(owner).unwrap_or_else(|error| {
                failure = Some(error);
                false
            })
        });
        if let Some(error) = failure {
            return Err(error);
        }
        bounds.push((ty, interface));
    }
    Ok(erased_upper_bound(&bounds)
        .filter(|erased| safe_cast || erased.non_null() != Ty::obj_name(crate::types::wk::any())))
}

#[cfg(test)]
mod tests {
    use super::cast_erasure;
    use crate::types::{Ty, TypeName};
    use std::convert::Infallible;

    fn any() -> Ty {
        Ty::nullable(Ty::obj("kotlin/Any"))
    }

    fn erasure(target: Ty, reified: bool, bounds: Option<Vec<Ty>>) -> Option<Ty> {
        let interface = |owner: TypeName| Ok::<_, Infallible>(owner.render().ends_with("Seq"));
        cast_erasure(target, false, |_| reified, |_, _| bounds.clone(), interface).unwrap()
    }

    /// A cast to a parameter checks its erased bound, keeps the bound's nullability, checks
    /// nothing for an unbounded or reified parameter, and reads a non-parameter as written.
    #[test]
    fn a_cast_to_a_parameter_checks_its_erased_first_bound() {
        let bound = Ty::obj("kotlin/CharSequence");
        let parameter = Ty::ty_param("T", bound);
        assert_eq!(erasure(parameter, false, None), Some(bound));
        assert_eq!(erasure(parameter, true, None), None);
        let nullable = Ty::ty_param("N", Ty::nullable(bound));
        assert_eq!(erasure(nullable, false, None), Some(Ty::nullable(bound)));
        assert_eq!(erasure(Ty::String, false, None), None);
        assert_eq!(erasure(Ty::ty_param("U", any()), false, None), None);
    }

    /// `<R : I> where R : C` erases to its class bound `C`, not to the first bound `I`.
    #[test]
    fn a_class_bound_written_after_an_interface_bound_is_the_erasure() {
        let interface = Ty::obj("test/Seq");
        let class = Ty::obj("test/Base");
        let parameter = Ty::ty_param("R", interface);
        assert_eq!(
            erasure(parameter, false, Some(vec![interface, class])),
            Some(class)
        );
    }
}
