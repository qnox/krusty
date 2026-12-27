//! `@MetaSerializable`: an annotation class carrying it makes the classes it annotates
//! serializable, as if they carried `@Serializable` without a serializer of their own, and is
//! recorded in their descriptors as a `@SerialInfo` annotation is.

use crate::plugins::implied_annotations::{append_implied, AnnotationImplication};
use crate::types::{type_name, ClassifierFactSource, ResolvedAnnotation, TypeName};

use super::SERIALIZABLE_FQ;

pub(super) const META_SERIALIZABLE_FQ: &str = "kotlinx/serialization/MetaSerializable";

pub(crate) fn annotation_implications() -> [AnnotationImplication; 1] {
    [AnnotationImplication {
        marker: type_name(META_SERIALIZABLE_FQ),
        implied: type_name(SERIALIZABLE_FQ),
    }]
}

/// The annotations of a classifier this compilation unit does not declare, with those its
/// meta-annotations imply.
pub(crate) fn classifier_annotations(
    classifiers: &dyn ClassifierFactSource,
    classifier: TypeName,
) -> Option<Vec<ResolvedAnnotation>> {
    let mut annotations = classifiers.classifier_annotations(classifier)?;
    let written = annotations
        .iter()
        .map(|application| application.annotation)
        .collect::<Vec<_>>();
    let mut effective = written.clone();
    append_implied(
        &annotation_implications(),
        &mut effective,
        |annotation, marker| {
            classifiers
                .classifier_annotations(annotation)
                .is_some_and(|meta| meta.iter().any(|meta| meta.annotation == marker))
        },
    );
    annotations.extend(effective.into_iter().skip(written.len()).map(|annotation| {
        ResolvedAnnotation {
            annotation,
            arguments: Vec::new(),
            facts: Default::default(),
            written: None,
        }
    }));
    Some(annotations)
}
