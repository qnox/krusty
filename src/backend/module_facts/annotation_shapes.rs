//! What a construction of an annotation class needs of it, for a class the file being compiled
//! does not declare.

use crate::fir::{DeclarationId, DeclarationKind, ResolvedModuleIndex};
use crate::libraries::LibraryType;
use crate::types::{AnnotationClassOrigin, AnnotationClassShape};

pub(super) fn primary_constructor(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<DeclarationId> {
    index
        .owned_declarations(declaration)
        .iter()
        .copied()
        .find(|&child| {
            index.declaration_anchor(child).is_some_and(|anchor| {
                anchor.kind == DeclarationKind::Constructor && anchor.sibling == 0
            })
        })
}

/// The shape of the annotation class `declaration` this module declares, with its checked defaults.
pub(super) fn of_source(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<AnnotationClassShape> {
    let elements = super::source_annotation_constructor(index, declaration)?.elements;
    let constructor = primary_constructor(index, declaration)?;
    let callable = index.callable_for_declaration(constructor)?;
    let declared = index.annotation_constructor_defaults(callable.id);
    let defaults = elements
        .iter()
        .enumerate()
        .map(|(ordinal, &(_, ty))| declared?.get(ordinal)?.as_ref()?.annotation_value(ty))
        .collect();
    Some(AnnotationClassShape {
        members: elements
            .iter()
            .map(|(name, ty)| (name.to_string(), *ty))
            .collect(),
        defaults,
        origin: AnnotationClassOrigin::Module,
    })
}

/// The shape a dependency's classifier record states.
pub(super) fn of_dependency(shape: &LibraryType) -> Option<AnnotationClassShape> {
    let parameters = shape.annotation_application()?.parameters;
    let defaults = parameters
        .names
        .iter()
        .map(|name| {
            shape
                .annotation_element_defaults
                .iter()
                .find(|(element, _)| &**element == name.as_str())
                .and_then(|(_, default)| default.value().cloned())
        })
        .collect();
    Some(AnnotationClassShape {
        members: parameters
            .names
            .iter()
            .cloned()
            .zip(parameters.types.iter().copied())
            .collect(),
        defaults,
        origin: AnnotationClassOrigin::Dependency(match shape.constructors.as_slice() {
            [constructor] => constructor.external_identity.map(|identity| identity.raw()),
            _ => None,
        }),
    })
}
