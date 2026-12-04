//! Serialization context for the checked dependency arena.

use crate::backend::{CheckedDependencyInlineBodies, DependencyExportSignatures};

use super::inline_ir::DeclarationSignatures;

pub(super) struct DependencyInlineBodies<'a> {
    pub(super) checked: &'a CheckedDependencyInlineBodies,
    pub(super) declarations: DeclarationSignatures,
    pub(super) exports: DependencyExportSignatures,
}

impl<'a> DependencyInlineBodies<'a> {
    pub(super) fn new(checked: &'a CheckedDependencyInlineBodies) -> Self {
        Self {
            checked,
            declarations: DeclarationSignatures::default(),
            exports: DependencyExportSignatures::default(),
        }
    }
}
