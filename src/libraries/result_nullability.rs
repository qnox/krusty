//! A callable's result nullability as its declaration states it.

use crate::types::{Ty, TyKind};

/// The non-null declared return type of a signature that a suspend override may need to publish
/// across a continuation boundary, or `None` when nullable / `Unit` / a non-carrier shape.
pub(crate) fn declared_nonnull_return(ty: Ty) -> Option<Ty> {
    if ty.is_nullable() {
        return None;
    }
    match ty.non_null().kind() {
        TyKind::Obj(owner, _) => Some(Ty::obj_name(owner)),
        TyKind::TyParam(..) | TyKind::Var(..) => Some(ty.non_null()),
        TyKind::DefinitelyNotNull(inner) if inner.is_ty_param() => Some(inner),
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
pub struct ReturnInfo {
    pub nullable: bool,
    pub class: Option<Ty>,
}

impl ReturnInfo {
    pub fn new(nullable: bool, class: Option<Ty>) -> Self {
        ReturnInfo { nullable, class }
    }

    pub fn apply(self, fallback: Ty) -> Ty {
        self.apply_with_class(self.class, fallback)
    }

    pub fn apply_with_class(self, class: Option<Ty>, fallback: Ty) -> Ty {
        let ret = match class {
            // Nullability wraps the declared generic result; it must not hide the already-solved
            // type arguments. Otherwise a dependency `Box<T>?` specialized as `Box<Base>?` is
            // collapsed back to raw `Box?` while the equivalent source declaration stays precise.
            Some(meta) if !fallback.non_null().type_args().is_empty() => {
                let specialized = Ty::obj_args(&meta.name(), fallback.non_null().type_args());
                if meta.is_platform_nullable() {
                    Ty::platform_nullable(specialized)
                } else {
                    specialized
                }
            }
            Some(meta) => meta,
            None => fallback,
        };
        if self.nullable && !ret.is_nullable() && (ret.boxed_ref().is_some() || ret.is_reference())
        {
            Ty::nullable(ret)
        } else {
            ret
        }
    }
}

/// kotlinc's Java signature enhancement of a callable's result nullability (`FirSignatureEnhancement`
/// with `computeQualifiersForOverride`).
///
/// A Java result with no nullability qualifier is flexible (`T!`). It becomes not-null when the
/// declaration says so itself (`@NotNull`), or when a declaration it overrides fixes the result
/// not-null: `StringBuilder.toString()` overrides `Any.toString(): String`. kotlinc marks such a
/// result with its `EnhancedNullability` attribute; the value is typed not-null, but nothing has
/// checked it, so committing it to a position whose declared type rejects `null` is guarded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultEnhancement {
    /// The declared result's nullability is the declaration's own.
    #[default]
    None,
    /// A JDK method realizing a mapped Kotlin builtin classifier (`java.lang.Throwable` for
    /// `kotlin.Throwable`). Kotlin's scope shows the builtin declaration such a method overrides,
    /// so an override gives it that declaration's result, not an enhanced one.
    MappedRealization,
    /// A flexible Java result (`T!`): the result an override enhancement makes it, which is the
    /// declared result without its head flexibility, specialized like the declared one.
    Flexible(Ty),
    /// [`Self::Flexible`] for a [`Self::MappedRealization`].
    MappedFlexible(Ty),
    /// The result is enhanced to not-null.
    NotNull,
}

#[cfg(test)]
mod tests {
    use super::declared_nonnull_return;
    use crate::types::{Ty, TyKind};

    #[test]
    fn declared_nonnull_return_covers_carriers_and_definitely_not_null() {
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let param = Ty::ty_param("T", bound);
        assert_eq!(declared_nonnull_return(Ty::String), Some(Ty::String));
        assert_eq!(
            declared_nonnull_return(Ty::obj_args("kotlin/collections/List", &[Ty::Int])),
            Some(Ty::obj("kotlin/collections/List"))
        );
        assert_eq!(declared_nonnull_return(param), Some(param));
        assert_eq!(
            declared_nonnull_return(param.definitely_non_null()),
            Some(Ty::ty_param("T", Ty::obj("kotlin/Any")))
        );
        assert_eq!(
            declared_nonnull_return(Ty::from(TyKind::DefinitelyNotNull(param))),
            Some(param)
        );
        assert_eq!(declared_nonnull_return(Ty::nullable(Ty::String)), None);
        assert_eq!(declared_nonnull_return(Ty::nullable(param)), None);
        assert_eq!(declared_nonnull_return(Ty::Unit), None);
    }
}
