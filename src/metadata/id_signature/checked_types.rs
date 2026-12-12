//! The common checked type adapter for Kotlin signature mangling.

use std::borrow::Cow;

use super::{ManglingError, SignatureType, TypeView};
use crate::types::{Ty, TyKind, TyParamName, TypeName};

/// The classes a classifier is declared in, outermost first, ending in the classifier itself: the
/// path below its package, as Kotlin writes it (`Map`, `Entry` for `Map.Entry`).
pub(crate) fn kotlin_class_path(classifier: TypeName) -> Vec<&'static str> {
    let mut path = Vec::new();
    let mut current = classifier;
    while let Some(owner) = current.exact_nested_owner() {
        path.push(
            current
                .nested_segment_within(owner)
                .expect("an exact nested classifier retains its owner's segment"),
        );
        current = owner;
    }
    path.push(current.segment_ref());
    path.reverse();
    path
}

/// The qualified name Kotlin writes for a classifier: its package and class path joined by dots.
pub(crate) fn kotlin_qualified_name(classifier: TypeName) -> String {
    let mut text = classifier.package().replace('/', ".");
    for segment in kotlin_class_path(classifier) {
        if !text.is_empty() {
            text.push('.');
        }
        text.push_str(segment);
    }
    text
}

/// A checked type as the signature mangler reads it: the type Kotlin IR writes for it.
impl SignatureType for Ty {
    type ParameterId = TyParamName;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        let (inner, nullable) = match self.kind() {
            TyKind::Nullable(inner) => (inner, true),
            _ => (*self, false),
        };
        let class = |fq_name: Cow<'static, str>, arguments: &'static [Ty]| TypeView::Class {
            fq_name,
            arguments: arguments.iter().collect(),
            nullable,
        };
        Ok(match inner.kind() {
            TyKind::Unit => class(Cow::Borrowed("kotlin.Unit"), &[]),
            TyKind::Nothing => class(Cow::Borrowed("kotlin.Nothing"), &[]),
            TyKind::Obj(classifier, arguments) => class(
                Cow::Owned(kotlin_qualified_name(classifier)),
                arguments.as_slice(),
            ),
            // A signature spells a function type by its class over every parameter, contexts and
            // receiver included: `suspend (A) -> R` is `SuspendFunction1<A, R>`.
            TyKind::Fun(shape) => {
                let class_name = match shape.suspend {
                    true => format!("kotlin.coroutines.SuspendFunction{}", shape.params.len()),
                    false => format!("kotlin.Function{}", shape.params.len()),
                };
                TypeView::Class {
                    fq_name: Cow::Owned(class_name),
                    arguments: shape.params.iter().chain([&shape.ret]).collect(),
                    nullable,
                }
            }
            TyKind::TyParam(name, _) => TypeView::Parameter { id: name, nullable },
            TyKind::InProjection(_) | TyKind::OutProjection(_) => match inner.interned_kind() {
                TyKind::InProjection(projected) => TypeView::In(projected),
                TyKind::OutProjection(projected) => TypeView::Out(projected),
                _ => unreachable!("the kind was matched as a projection"),
            },
            TyKind::StarProjection(_) => TypeView::Star,
            _ => return Err(ManglingError::new(format!("unsigned type {self:?}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    #[test]
    fn a_nested_classifier_is_written_with_dots_below_its_package() {
        let entry = type_name("kotlin/collections/Map").nested_child("Entry");
        assert_eq!(kotlin_qualified_name(entry), "kotlin.collections.Map.Entry");
        assert_eq!(kotlin_class_path(entry), ["Map", "Entry"]);
        assert_eq!(kotlin_qualified_name(type_name("Top")), "Top");
        assert_eq!(kotlin_class_path(type_name("Top")), ["Top"]);
    }

    #[test]
    fn mangling_preserves_literal_dollars_in_nested_class_names() {
        let nested = type_name("fixture/Outer").nested_child("$serializer");
        assert_eq!(kotlin_class_path(nested), ["Outer", "$serializer"]);
        let ty = Ty::obj_name(nested);
        let TypeView::Class { fq_name, .. } = ty.view().unwrap() else {
            panic!("a classifier has a class encoding");
        };
        assert_eq!(fq_name, "fixture.Outer.$serializer");
    }
}
