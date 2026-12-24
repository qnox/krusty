//! Logical array construction, element access, and generated member rendering.

use super::{prim_array_element, prim_array_name, wk, Ty, TyKind};

impl Ty {
    /// An array whose element is `elem`, choosing the array *kind* the way Kotlin does: a primitive
    /// element yields the specialized primitive array (`Int` → `IntArray` = `Obj("kotlin/IntArray")`,
    /// `[I`), any reference element yields the boxed `Array<T>` (`String` → `Obj("kotlin/Array", [String])`,
    /// `[Ljava/lang/String;`). To force a boxed `Array<Int>` (`[Ljava/lang/Integer;`) construct it
    /// directly as `Ty::obj_args_name(wk::array(), &[Ty::Int])`.
    pub fn array(elem: Ty) -> Ty {
        match prim_array_name(elem) {
            Some(n) => Ty::obj(n),
            None => Ty::obj_args_name(wk::array(), &[elem]),
        }
    }

    /// The element type if this is an array — a primitive specialized array (`IntArray` → `Int`) or a
    /// Kotlin `Array<T>` carried as `Obj("kotlin/Array", [T])` (its *logical* element, e.g. `Int` for
    /// `Array<Int>`; the wrapper boxing is the backend's concern, not the type's). A non-null flexible
    /// Java array is [`TyKind::MutabilityFlexible`] of that array; the element is the invariant lower
    /// bound's element.
    pub fn array_elem(self) -> Option<Ty> {
        match self.kind() {
            TyKind::Obj(n, args) if n == wk::array() => args.first().copied(),
            TyKind::Obj(n, _) => prim_array_element(n),
            TyKind::TyParam(_, inner)
            | TyKind::Var(_, inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.array_elem(),
            _ => None,
        }
    }

    /// The type produced by READING one element from this array. [`Ty::array_elem`] preserves the
    /// classifier argument exactly, including a use-site projection; an expression cannot itself
    /// have that projection wrapper. Reading `Array<out T>` yields `T`, while an `in`-projected
    /// array exposes only nullable `Any`. Primitive and invariant arrays keep their declared element.
    /// A [`TyKind::MutabilityFlexible`] array is read through its lower bound, so a Java
    /// `String @NotNull ...` still yields the element an expanded call passes.
    pub fn array_read_elem(self) -> Option<Ty> {
        if let TyKind::MutabilityFlexible(inner) = self.kind() {
            return inner.array_read_elem();
        }
        let element = self.array_elem()?;
        Some(match element.kind() {
            TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => inner,
            TyKind::InProjection(_) => Ty::nullable(Ty::obj("kotlin/Any")),
            _ => element,
        })
    }

    /// `Array<out element>`: the type of an array whose elements may be any subtype of `element`,
    /// as a reference `vararg` accepts it when a whole array is passed for it.
    pub fn spread_array(element: Ty) -> Ty {
        Ty::obj_args_name(wk::array(), &[Ty::out_projection(element)])
    }

    /// The type a whole array must have to fill a `vararg` parameter whose declared array type is
    /// `self`: a reference array is read through its element, so `Array<out E>` fits; a primitive
    /// array keeps its declared type.
    pub fn vararg_whole_array_expectation(self) -> Ty {
        match self.array_read_elem() {
            Some(element) if self.is_reference_array() => Ty::spread_array(element),
            _ => self,
        }
    }

    /// Whether this type is any array — a primitive specialized array (`kotlin/IntArray`, …) or a boxed
    /// `Array<T>` (`Obj("kotlin/Array", [T])`). The single array-ness predicate; consumers must use this
    /// instead of pattern-matching a specific spelling so the representation can migrate under them.
    /// A [`TyKind::MutabilityFlexible`] array is an array: the interval does not hide the classifier.
    pub fn is_array(self) -> bool {
        match self.kind() {
            TyKind::MutabilityFlexible(inner) => inner.is_array(),
            TyKind::Obj(n, _) => n == wk::array() || prim_array_element(n).is_some(),
            _ => false,
        }
    }

    /// Whether this is a boxed `Array<T>` (`aaload`/`aastore`, elements stored as objects) as opposed to
    /// a primitive specialized array (`IntArray` → `iaload`/`iastore`). The only bit the backend needs to
    /// pick array opcodes; a reference array boxes primitive [`array_elem`]s at the store boundary.
    /// A [`TyKind::MutabilityFlexible`] reference array stays a reference array.
    pub fn is_reference_array(self) -> bool {
        match self.kind() {
            TyKind::MutabilityFlexible(inner) => inner.is_reference_array(),
            TyKind::Obj(n, _) => n == wk::array(),
            _ => false,
        }
    }

    /// The type Kotlin declares for a `vararg` parameter whose recorded array type is `self`: a
    /// reference vararg of element `E` is declared `Array<out E>`, though common IR records the
    /// invariant `Array<E>` its body reads. A primitive array is declared as recorded. `None` for a
    /// reference array with no element.
    pub fn declared_vararg(self) -> Option<Ty> {
        if !self.is_reference_array() {
            return Some(self);
        }
        let element = self.array_elem()?;
        let element = match element.kind() {
            TyKind::OutProjection(inner) => inner,
            _ => element,
        };
        Some(Ty::obj_args_name(
            wk::array(),
            &[Ty::out_projection(element)],
        ))
    }

    /// Whether this is an unsigned specialized array (`UIntArray`, …): a value class over the
    /// signed array of its width, which Kotlin renders, compares and hashes through its own members
    /// rather than as an array.
    pub fn is_unsigned_array(self) -> bool {
        matches!(self.kind(), TyKind::Obj(n, _)
            if prim_array_element(n).is_some_and(|element| element.is_unsigned()))
    }

    /// The unsigned array classifier type (`kotlin.UByteArray`, `kotlin.UShortArray`,
    /// `kotlin.UIntArray`, or `kotlin.ULongArray`) if this type or its upper/lower bound denotes an
    /// unsigned specialized array, and `None` otherwise.
    pub fn unsigned_array_ty(self) -> Option<Ty> {
        match self.kind() {
            TyKind::Obj(n, _)
                if prim_array_element(n).is_some_and(|element| element.is_unsigned()) =>
            {
                Some(Ty::obj_name(n))
            }
            TyKind::TyParam(_, inner)
            | TyKind::Var(_, inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.unsigned_array_ty(),
            _ => None,
        }
    }

    /// Whether a generated `toString` renders a property of this type by its CONTENTS (`[1, 2]`),
    /// as Kotlin's data and value classes render an array property. An unsigned array is a value
    /// class and renders through its own `toString` (`UIntArray(storage=[1])`), so it is not one.
    pub fn renders_array_contents(self) -> bool {
        let ty = self.non_null();
        ty.is_array() && !ty.is_unsigned_array()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_signed_and_reference_arrays_render_by_content() {
        for name in [
            "kotlin/IntArray",
            "kotlin/LongArray",
            "kotlin/BooleanArray",
            "kotlin/CharArray",
        ] {
            assert!(Ty::obj(name).renders_array_contents(), "{name}");
            assert!(
                Ty::nullable(Ty::obj(name)).renders_array_contents(),
                "{name}?"
            );
            assert!(!Ty::obj(name).is_unsigned_array(), "{name}");
        }
        assert!(Ty::obj_args("kotlin/Array", &[Ty::String]).renders_array_contents());
        for name in [
            "kotlin/UByteArray",
            "kotlin/UShortArray",
            "kotlin/UIntArray",
            "kotlin/ULongArray",
        ] {
            let unsigned = Ty::obj(name);
            assert!(unsigned.is_array(), "{name}");
            assert!(unsigned.is_unsigned_array(), "{name}");
            assert!(!unsigned.renders_array_contents(), "{name}");
            assert!(!Ty::nullable(unsigned).renders_array_contents(), "{name}?");
        }
        assert!(!Ty::String.renders_array_contents());
    }

    #[test]
    fn mutability_flexible_array_is_read_through_its_lower_bound() {
        let element = Ty::platform_nullable(Ty::String);
        let array = Ty::mutability_flexible(Ty::array(element));
        assert_eq!(array.array_elem(), Some(element));
        assert_eq!(array.array_read_elem(), Some(element));
        assert!(array.is_array());
        assert!(array.is_reference_array());

        let projected = Ty::mutability_flexible(Ty::obj_args(
            "kotlin/Array",
            &[Ty::out_projection(Ty::String)],
        ));
        assert_eq!(projected.array_elem(), Some(Ty::out_projection(Ty::String)));
        assert_eq!(projected.array_read_elem(), Some(Ty::String));
        assert!(projected.is_array());
        assert!(projected.is_reference_array());

        let primitive = Ty::mutability_flexible(Ty::obj("kotlin/IntArray"));
        assert_eq!(primitive.array_elem(), Some(Ty::Int));
        assert_eq!(primitive.array_read_elem(), Some(Ty::Int));
        assert!(primitive.is_array());
        assert!(!primitive.is_reference_array());

        let list = Ty::mutability_flexible(Ty::obj("kotlin/collections/MutableList"));
        assert_eq!(list.array_elem(), None);
        assert_eq!(list.array_read_elem(), None);
        assert!(!list.is_array());
        assert!(!list.is_reference_array());
    }

    #[test]
    fn unsigned_array_ty_extracts_classifier_across_bounds_and_wrappers() {
        for name in [
            "kotlin/UByteArray",
            "kotlin/UShortArray",
            "kotlin/UIntArray",
            "kotlin/ULongArray",
        ] {
            let expected = Ty::obj(name);
            assert_eq!(expected.unsigned_array_ty(), Some(expected), "{name}");
            assert_eq!(
                Ty::platform_nullable(expected).unsigned_array_ty(),
                Some(expected),
                "{name}!"
            );
            assert_eq!(
                Ty::mutability_flexible(expected).unsigned_array_ty(),
                Some(expected),
                "flex {name}"
            );
            assert_eq!(
                Ty::ty_param("T", expected).unsigned_array_ty(),
                Some(expected),
                "T : {name}"
            );
        }
        assert_eq!(Ty::obj("kotlin/IntArray").unsigned_array_ty(), None);
        assert_eq!(
            Ty::obj_args("kotlin/Array", &[Ty::UInt]).unsigned_array_ty(),
            None
        );
        assert_eq!(Ty::String.unsigned_array_ty(), None);
    }
}
