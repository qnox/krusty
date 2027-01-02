//! External override facts selected by the frontend, as common IR carries them to the backends.

use crate::fir::{ExternalCallableId, ResolvedDependencySuperclass};
use crate::types::OverriddenDeclaration;

use super::IrFile;

/// External override and local dependency superclass facts carried on [`IrFile`].
#[derive(Clone, Debug, Default)]
pub struct ExternalOverriddenDeclarations {
    /// Selected dependency declaration → the exact declarations it overrides, from the member
    /// hierarchy. Keyed by the stable declaration identity rather than by a call expression, so
    /// every copy of a call (an inlined body, a cloned lambda) shares it; the backend handoff
    /// freezes it into that declaration's [`crate::backend::BackendCallableFact`].
    pub by_callable: crate::fx_hash::HashMap<ExternalCallableId, Box<[OverriddenDeclaration]>>,
    /// The dependency classes this file's body-local classes extend that the module-wide numbering
    /// does not cover; a backend numbers their members from the provider's declarations.
    pub local_dependency_superclasses: Vec<ResolvedDependencySuperclass>,
}

impl IrFile {
    /// Join one checked call's overridden declarations into its selected declaration's record.
    pub(crate) fn record_external_overridden_declarations(
        &mut self,
        declaration: ExternalCallableId,
        overridden: &[OverriddenDeclaration],
    ) {
        if overridden.is_empty() {
            return;
        }
        let recorded = self
            .external_overridden_declarations
            .by_callable
            .entry(declaration)
            .or_default();
        let additions = overridden
            .iter()
            .filter(|identity| !recorded.contains(identity))
            .cloned()
            .collect::<Vec<_>>();
        if !additions.is_empty() {
            let mut joined = recorded.to_vec();
            joined.extend(additions);
            *recorded = joined.into_boxed_slice();
        }
    }
}
