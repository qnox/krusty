//! The checked annotations a body-local function and its value parameters declare.
//!
//! A local function is not a module declaration, so metadata handoff cannot join its annotations
//! on a [`crate::fir::DeclarationId`]. The checker records them on the function's body instead,
//! and lowering attaches them to the lifted IR function in physical parameter order.

use super::FirBody;
use crate::ir::DeclarationAnnotations;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirLocalFunctionAnnotations {
    pub function: DeclarationAnnotations,
    /// Checked annotations for each source parameter (`context` parameters, then value
    /// parameters); empty when no parameter declares annotations.
    pub parameters: Box<[DeclarationAnnotations]>,
}

impl FirBody {
    pub fn set_local_annotations(&mut self, annotations: FirLocalFunctionAnnotations) {
        if annotations.function.declares_annotations() || !annotations.parameters.is_empty() {
            self.local_annotations = Some(Box::new(annotations));
        } else {
            self.local_annotations = None;
        }
    }

    pub fn local_annotations(&self) -> Option<&FirLocalFunctionAnnotations> {
        self.local_annotations.as_deref()
    }

    pub(super) fn local_annotations_payload_bytes(&self) -> usize {
        self.local_annotations.as_ref().map_or(0, |annotations| {
            std::mem::size_of::<FirLocalFunctionAnnotations>()
                + annotations.parameters.len() * std::mem::size_of::<DeclarationAnnotations>()
        })
    }
}
