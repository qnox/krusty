//! The backend-agnostic generic signature of a declaration and its type-parameter entries.

use crate::types::{Ty, TyKind};

/// Backend-agnostic generic-signature shape of a declaration (the data a JVM `Signature` / a future
/// platform's equivalent needs). NO target descriptors here — each backend formats its own.
#[derive(Clone, Debug)]
pub struct IrGenericSig {
    /// Each declared type parameter with its complete semantic bound shape. Whether that bound is an
    /// interface is declaration metadata, not something a backend may infer from a physical name.
    pub type_params: Vec<IrTypeParameter>,
    /// Complete semantic callable parameters for a function signature. An extension receiver occupies
    /// its physical context-boundary slot so a backend signature retains its declared generic type;
    /// declaration metadata separates that slot back into a receiver. Empty for a class signature.
    pub params: Vec<Ty>,
    /// Complete semantic return type for a function signature. `None` for a class signature.
    pub ret: Option<Ty>,
    /// For a CLASS signature with a PARAMETERIZED supertype: the superclass + superinterfaces as
    /// platform-agnostic `Ty`s carrying their type arguments (`[Any, Operation<Result<Int>>]`), so a
    /// cross-module reader recovers a member's concrete generic return. The backend formats these into the
    /// JVM `Signature` string. Empty ⇒ no parameterized supertype (backend emits the default `Object`
    /// superclass). Empty for a function signature.
    pub supers: Vec<Ty>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrTypeParameter {
    pub name: String,
    pub semantic_name: String,
    pub bounds: Vec<(Ty, bool)>,
    pub variance: crate::types::TypeVariance,
    /// Kotlin declaration capability retained for targets that materialize runtime type operations.
    /// The JVM consumes it when choosing its reified-operation marker representation.
    pub reified: bool,
    /// This entry is a type parameter a lifted local or anonymous function captures from an
    /// enclosing declaration, signed ahead of its own. It keeps that declaration's identity and
    /// reified capability; the function whose signature lists it does not declare it.
    pub captured_from_enclosing: bool,
    /// The type a use of this parameter erases to, by kotlinc's `eraseTypeParameters`: the class
    /// of the first bound with every argument star-projected, nullable where the bound is.
    /// `None` when the bound has no class erasure (a function type). See [`erased_upper_bound`].
    pub erased_upper_bound: Option<Ty>,
}

impl IrTypeParameter {
    /// A use of this parameter as a type.
    pub fn ty(&self) -> Ty {
        Ty::ty_param(&self.semantic_name, self.upper_bound())
    }

    /// The representative upper bound: the first declared bound, else `Any?`.
    pub fn upper_bound(&self) -> Ty {
        self.bounds
            .first()
            .map_or(Ty::nullable(Ty::obj("kotlin/Any")), |(bound, _)| *bound)
    }
}

impl IrGenericSig {
    /// The type parameters the signed declaration itself declares, without the ones a lifted
    /// local or anonymous function captures from an enclosing declaration.
    pub fn declared_type_parameters(&self) -> impl Iterator<Item = &IrTypeParameter> {
        self.type_params
            .iter()
            .filter(|parameter| !parameter.captured_from_enclosing)
    }

    /// Each declared type parameter as its formal type argument (`T`, `U`, ...) in declaration order.
    pub fn declared_type_arguments(&self) -> Box<[Ty]> {
        self.declared_type_parameters()
            .map(|parameter| parameter.ty())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }
}

impl super::IrFile {
    /// The declared type arguments of `function` as its own formal parameters in declaration order.
    pub fn declared_type_arguments(&self, function: super::FunId) -> Box<[Ty]> {
        self.signatures
            .get(&function)
            .map_or_else(Box::default, IrGenericSig::declared_type_arguments)
    }
}

/// The position of the bound a type parameter erases through (kotlinc's `erasedUpperBound`): the
/// first written class bound, otherwise the first written bound. `None` for a parameter with no
/// written bound.
pub fn primary_bound(bounds: &[(Ty, bool)]) -> Option<usize> {
    bounds
        .iter()
        .position(|(bound, is_interface)| !*is_interface && !bound.non_null().is_ty_param())
        .or_else(|| (!bounds.is_empty()).then_some(0))
}

/// kotlinc's erasure of a type parameter declared with `bounds` (`eraseTypeParameters` over the
/// parameter's erased upper bound): its primary bound ([`primary_bound`]) erased by
/// [`erased_occurrence`], or `Any?` without a bound.
pub fn erased_upper_bound(bounds: &[(Ty, bool)]) -> Option<Ty> {
    match primary_bound(bounds) {
        Some(index) => erased_occurrence(bounds[index].0),
        None => Some(Ty::nullable(Ty::obj("kotlin/Any"))),
    }
}

/// The class type `ty` erases to: a class with every argument a star projection, so a bound
/// naming its own parameter (`Comparable<T>`) erases to `Comparable<*>` without visiting the use.
/// A type-parameter occurrence erases as the primary bound it carries does. The result is nullable
/// when a nullable type lies on that chain, unless a definitely-non-null one does. `None` for a
/// type with no class erasure (a function type), or a chain that returns to a parameter.
pub fn erased_occurrence(ty: Ty) -> Option<Ty> {
    let mut nullable = false;
    let mut definitely_non_null = false;
    let mut visited = Vec::new();
    let mut current = ty;
    loop {
        match current.kind() {
            // A Java value's `V!` is kotlinc's flexible type; its mangling reads it as `V?`.
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => {
                nullable = true;
                current = inner;
            }
            TyKind::DefinitelyNotNull(inner) => {
                definitely_non_null = true;
                current = inner;
            }
            TyKind::TyParam(name, bound) => {
                if visited.contains(&name) {
                    return None;
                }
                visited.push(name);
                current = bound;
            }
            TyKind::Obj(class, args) => {
                let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
                let erased = Ty::obj_args_name(class, &vec![star; args.len()]);
                return Some(if nullable && !definitely_non_null {
                    Ty::nullable(erased)
                } else {
                    erased
                });
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn any() -> Ty {
        Ty::nullable(Ty::obj("kotlin/Any"))
    }

    /// `T : Comparable<T>` erases to `Comparable<*>` without visiting its own use, a bound naming
    /// another parameter erases as that parameter, and no bound is `Any?`.
    #[test]
    fn a_type_parameter_erases_to_its_first_bound_s_star_projected_class() {
        let comparable_star = Ty::obj_args("kotlin/Comparable", &[Ty::star_projection(any())]);
        let recursive = Ty::obj_args("kotlin/Comparable", &[Ty::ty_param("T", any())]);
        assert_eq!(
            erased_upper_bound(&[(recursive, true)]),
            Some(comparable_star)
        );
        let through = Ty::nullable(Ty::ty_param("U", Ty::obj("kotlin/CharSequence")));
        assert_eq!(
            erased_upper_bound(&[(through, false)]),
            Some(Ty::nullable(Ty::obj("kotlin/CharSequence")))
        );
        assert_eq!(erased_upper_bound(&[]), Some(any()));
        // `where T : Marker, T : Base` erases to the class bound, whichever is written first.
        let marker = (Ty::obj("lib/Marker"), true);
        let base = (Ty::obj("lib/Base"), false);
        assert_eq!(
            erased_upper_bound(&[marker, base]),
            Some(Ty::obj("lib/Base"))
        );
        assert_eq!(erased_upper_bound(&[marker]), Some(Ty::obj("lib/Marker")));
        assert_eq!(
            erased_upper_bound(&[(Ty::fun(Vec::new(), Ty::obj("kotlin/Unit")), true)]),
            None
        );
    }
}
