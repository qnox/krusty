//! The property whose own accessor body a declaration checks.

use crate::fir::{DeclarationId, PropertyId, ResolvedModuleIndex};

/// Property whose own accessor body `declaration` checks. A nested initializer is not an accessor
/// and therefore keeps the enclosing accessor property supplied by the body-check session.
pub(in crate::fir::body_check) fn accessor_property(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<PropertyId> {
    index
        .declaration_anchor(declaration)
        .filter(|anchor| anchor.kind == crate::fir::DeclarationKind::Accessor)
        .and_then(|anchor| anchor.owner)
        .and_then(|property| index.property_for_declaration(property))
}
