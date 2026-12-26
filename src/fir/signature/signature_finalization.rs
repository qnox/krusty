//! The signature publication boundary: which declarations resolved, and which did not.

use super::{DeclarationId, DiagnosticId, ResolvedModuleIndex, SignatureState};
use crate::fx_hash::HashMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignatureFinalizationError {
    /// Required declarations that were not resolved, in the caller's stable declaration order.
    pub declarations: Vec<(DeclarationId, Option<DiagnosticId>)>,
}

/// Force the signature publication boundary. A computing/uncomputed/failed declaration cannot be
/// represented in the returned index, and the input states are consumed so no lazy state travels
/// into FIR checking.
pub fn finalize_signatures(
    required: impl IntoIterator<Item = DeclarationId>,
    states: HashMap<DeclarationId, SignatureState>,
) -> Result<ResolvedModuleIndex, SignatureFinalizationError> {
    let (index, declarations) = finalize_signatures_recovering(required, states);
    if declarations.is_empty() {
        Ok(index)
    } else {
        Err(SignatureFinalizationError { declarations })
    }
}

pub(super) fn finalize_signatures_recovering(
    required: impl IntoIterator<Item = DeclarationId>,
    mut states: HashMap<DeclarationId, SignatureState>,
) -> (
    ResolvedModuleIndex,
    Vec<(DeclarationId, Option<DiagnosticId>)>,
) {
    let mut index = ResolvedModuleIndex::default();
    let mut declarations = Vec::new();
    for declaration in required {
        match states.remove(&declaration) {
            Some(SignatureState::Resolved(signature)) => {
                index.signatures.insert(declaration, signature);
            }
            Some(SignatureState::Failed(diagnostic)) => {
                declarations.push((declaration, Some(diagnostic)));
            }
            other @ (Some(SignatureState::Uncomputed | SignatureState::Computing) | None) => {
                crate::trace_compiler!(
                    "fir",
                    "signature solver has no result for {declaration:?}: state={}",
                    match other {
                        Some(SignatureState::Uncomputed) => "uncomputed",
                        Some(SignatureState::Computing) => "computing",
                        _ => "absent",
                    },
                );
                declarations.push((declaration, None));
            }
        }
    }
    (index, declarations)
}
