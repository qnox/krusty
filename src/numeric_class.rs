//! `@kotlin.NumericClass` facts shared by the checker and the symbol resolver: which builtin integer
//! types an annotated class actualizes, and when one integer type fits into another.

use crate::symbol_source::SymbolSource;
use crate::types::{AnnotationValue, ResolvedAnnotation, Ty};

/// The builtin integer types, narrowest first. A value converts only toward a wider type of its own
/// signedness: signed integers and unsigned integers never convert to one another.
const SIGNED: [Ty; 4] = [Ty::Byte, Ty::Short, Ty::Int, Ty::Long];
const UNSIGNED: [Ty; 4] = [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong];

/// Whether a value of the builtin integer type `from` fits into `to`: both are signed or both are
/// unsigned, and `to` is at least as wide.
pub(crate) fn integer_fits_into(from: Ty, to: Ty) -> bool {
    [SIGNED, UNSIGNED].iter().any(|family| {
        let position = |ty: Ty| family.iter().position(|&candidate| candidate == ty);
        matches!((position(from), position(to)), (Some(from), Some(to)) if from <= to)
    })
}

pub(crate) fn is_builtin_integer(ty: Ty) -> bool {
    SIGNED.contains(&ty) || UNSIGNED.contains(&ty)
}

/// The builtin types a `@kotlin.NumericClass` annotation among `annotations` names, or `None` when
/// the classifier carries no such annotation.
pub(crate) fn actualizations_of(annotations: &[ResolvedAnnotation]) -> Option<Vec<Ty>> {
    let annotation = crate::types::type_name("kotlin/NumericClass");
    let applied = annotations
        .iter()
        .find(|applied| applied.annotation == annotation)?;
    let mut actualizations = Vec::new();
    let mut pending = applied
        .arguments
        .iter()
        .map(|(_, value)| value)
        .collect::<Vec<_>>();
    while let Some(value) = pending.pop() {
        match value {
            AnnotationValue::Array(values) => pending.extend(values),
            AnnotationValue::Class(class) => actualizations.push(class.canonical_semantic()),
            _ => {}
        }
    }
    Some(actualizations)
}

/// Whether a class actualizing `actualizations` converts to the builtin integer `target`: every
/// actualization fits into it.
pub(crate) fn class_converts_to_integer(actualizations: &[Ty], target: Ty) -> bool {
    is_builtin_integer(target)
        && !actualizations.is_empty()
        && actualizations
            .iter()
            .all(|&actualization| integer_fits_into(actualization, target))
}

/// The selected annotation of `ty` as published by its source, when enabled for that source.
pub(crate) fn actualizations(source: &dyn SymbolSource, ty: Ty) -> Option<Vec<Ty>> {
    source.numeric_class_actualizations(ty.non_null().kotlin_class_internal()?)
}

/// An extension on a builtin integer can accept an annotated receiver when every realization
/// fits into that integer.
pub(crate) fn receiver_converts(source: &dyn SymbolSource, receiver: Ty, target: Ty) -> bool {
    !receiver.is_nullable()
        && !target.is_nullable()
        && actualizations(source, receiver).is_some_and(|actualizations| {
            class_converts_to_integer(&actualizations, target.canonical_semantic())
        })
}

/// An annotated parameter is more specific than an otherwise equally applicable ordinary one.
pub(crate) fn is_more_specific(source: &dyn SymbolSource, left: Ty, right: Ty) -> bool {
    actualizations(source, left).is_some() && actualizations(source, right).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_integer_fits_only_a_type_of_its_signedness_at_least_as_wide() {
        assert!(integer_fits_into(Ty::Int, Ty::Long));
        assert!(integer_fits_into(Ty::Long, Ty::Long));
        assert!(integer_fits_into(Ty::UInt, Ty::ULong));
        assert!(!integer_fits_into(Ty::Long, Ty::Int));
        assert!(!integer_fits_into(Ty::Int, Ty::ULong));
        assert!(!integer_fits_into(Ty::UInt, Ty::Long));
        assert!(!integer_fits_into(Ty::Boolean, Ty::Long));
    }

    #[test]
    fn a_class_converts_to_an_integer_every_actualization_fits_into() {
        assert!(class_converts_to_integer(&[Ty::Int], Ty::Long));
        assert!(class_converts_to_integer(&[Ty::Int, Ty::Long], Ty::Long));
        assert!(!class_converts_to_integer(&[Ty::Int, Ty::Long], Ty::Int));
        assert!(!class_converts_to_integer(&[Ty::UInt], Ty::Long));
        assert!(!class_converts_to_integer(&[], Ty::Long));
        assert!(!class_converts_to_integer(&[Ty::Int], Ty::String));
    }
}
