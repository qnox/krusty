//! Annotations a plugin reads through a meta-annotation: an annotation class carrying `marker`
//! makes every class it annotates count, for plugins, as also annotated `implied`
//! (kotlinx.serialization's `@MetaSerializable`). Only direct meta-annotations count. The implied
//! annotation is a plugin's view of the class; the declaration's own annotations, and so its
//! metadata, stay as written.

use crate::types::TypeName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnnotationImplication {
    pub marker: TypeName,
    pub implied: TypeName,
}

/// Append to `annotations` what they imply. `carries` answers whether the annotation class named
/// first is annotated with the one named second. Appending keeps the ordinals of the written
/// applications, which class-literal arguments are grouped by.
pub(crate) fn append_implied(
    implications: &[AnnotationImplication],
    annotations: &mut Vec<TypeName>,
    mut carries: impl FnMut(TypeName, TypeName) -> bool,
) {
    for implication in implications {
        if !annotations.contains(&implication.implied)
            && annotations
                .iter()
                .any(|&annotation| carries(annotation, implication.marker))
        {
            annotations.push(implication.implied);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    #[test]
    fn a_marked_annotation_implies_once_and_keeps_written_ordinals() {
        let implication = AnnotationImplication {
            marker: type_name("lib/Marker"),
            implied: type_name("lib/Implied"),
        };
        let route = type_name("demo/Route");
        let other = type_name("demo/Other");
        let carries = |annotation, marker| annotation == route && marker == implication.marker;

        let mut marked = vec![other, route];
        append_implied(&[implication], &mut marked, carries);
        append_implied(&[implication], &mut marked, carries);
        assert_eq!(marked, [other, route, implication.implied]);

        let mut unmarked = vec![other];
        append_implied(&[implication], &mut unmarked, carries);
        assert_eq!(unmarked, [other]);
    }
}
