//! The type aliases a source file declares, as its metadata records them.

use super::DeclarationAnnotations;
use crate::types::Ty;

#[derive(Clone, Debug, PartialEq)]
pub struct IrTypeAliasFormal {
    /// Name written by the source declaration and emitted in Kotlin metadata.
    pub source_name: String,
    /// Stable semantic identity carried by every resolved occurrence in the expansion.
    pub semantic_name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrTypeAlias {
    pub name: String,
    pub formals: Vec<IrTypeAliasFormal>,
    pub expansion: Ty,
    pub visibility: crate::types::Visibility,
    pub expansion_spelling: crate::spelling::Spelled,
    pub source_order: u32,
    /// The checked applications written on the alias. Handoff fills them for a top-level alias;
    /// a backend that has no place for them on its target ignores the field.
    pub annotations: DeclarationAnnotations,
}
