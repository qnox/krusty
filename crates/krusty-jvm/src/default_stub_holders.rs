//! The interfaces whose `$default` stubs live on their `$DefaultImpls` holder.
//!
//! Under `-jvm-default=disable` nothing executable is emitted on an interface, the `$default`
//! stub of a member with default parameters included: the stub is a static of
//! `<Iface>$DefaultImpls`. A class declared in such a default argument is enclosed by that
//! method, so its `EnclosingMethod` names the holder, not the interface.

use krusty::fx_hash::HashSet;
use krusty::ir::IrFile;
use krusty::jvm::emit_modes::JvmDefaultMode;
use krusty::types::TypeName;

#[derive(Default)]
pub(crate) struct DefaultStubHolders {
    interfaces: HashSet<TypeName>,
}

impl DefaultStubHolders {
    pub(crate) fn select(ir: &IrFile, module: JvmDefaultMode) -> Self {
        let interfaces = ir
            .classes
            .iter()
            .filter(|class| class.is_interface)
            .filter(|class| {
                crate::declared_jvm_default::of_class(class, module) == JvmDefaultMode::Disable
            })
            .map(|class| class.fq_name)
            .collect();
        Self { interfaces }
    }

    pub(crate) fn holds_stubs_of(&self, interface: TypeName) -> bool {
        self.interfaces.contains(&interface)
    }
}
