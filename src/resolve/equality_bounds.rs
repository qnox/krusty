//! The compiler-known equality bound a receiver's `equals` declaration carries.

use super::{Checker, Ty};

impl Checker<'_> {
    /// Compiler-known equality bound selected by the receiver's semantic `equals` declaration.
    /// The closest declaration wins; inherited bounds remain available when an override omits the
    /// annotation because the bound is part of the overridden parameter contract.
    pub(super) fn equality_bound_for_receiver(&self, receiver: Ty) -> Option<Ty> {
        receiver.non_null().obj_internal()?;
        // Current-module and dependency classifiers share the federated semantic provider. Walk
        // that one hierarchy so an inherited bound survives module boundaries without reopening a
        // parser-era class signature.
        let source = self.fed_source();
        let mut pending = vec![receiver.non_null()];
        let mut visited = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop() {
            let Some(classifier) = current.obj_internal() else {
                continue;
            };
            if !visited.insert(classifier) {
                continue;
            }
            let callables =
                crate::symbol_resolver::declared_member_callables(&source, current, "equals");
            if let Some(bound) = callables
                .functions()
                .iter()
                .filter(|function| function.semantic_params().len() == 1)
                .find_map(|function| function.callable.equality_bound)
            {
                return Some(bound);
            }
            pending.extend(crate::symbol_resolver::direct_supertypes(&source, current));
        }
        None
    }
}
