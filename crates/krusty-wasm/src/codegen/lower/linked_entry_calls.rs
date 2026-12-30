//! Calls of entries another unit publishes, reached through the link the module reserved for them
//! (see `krusty::backend::instance_links`).

use super::*;
use krusty::backend::instance_links::InstanceEntry;
use krusty::ir::DependencySupportEntry;

impl Body<'_> {
    /// A call of a file initializer or static-field accessor that a dependency support unit emits.
    pub(super) fn dependency_support_entry_call(
        &mut self,
        entry: &DependencySupportEntry,
        params: &[Ty],
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let instance = InstanceEntry::DependencySupport(entry.clone());
        self.linked_entry_call(&instance, params, args)
    }

    /// A call of a static a plugin generated on a class another file declares.
    pub(super) fn generated_static_call(
        &mut self,
        owner: TypeName,
        name: &str,
        params: &[Ty],
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let instance = InstanceEntry::GeneratedStatic {
            owner,
            name: name.to_string(),
        };
        self.linked_entry_call(&instance, params, args)
    }

    fn linked_entry_call(
        &mut self,
        instance: &InstanceEntry,
        params: &[Ty],
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let function = self
            .calls
            .instance(instance)
            .ok_or_else(|| "a call of an entry that was not linked".to_string())?;
        self.direct_call(function, params, args)
    }
}
