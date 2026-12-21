//! The JVM backend's lowering of compiler-generated members into IR functions.
//!
//! A member the JVM writes that no source declares (an `access$…` bridge, a `$default` wrapper, a
//! forwarder) is built here as an ordinary [`IrFunction`] with the positions of the declaration it
//! stands for, and emitted by the same method emission as a source function. Its line table,
//! casts, null checks and debug locals therefore come from the one expression codegen instead of
//! a bytecode writer of the family's own.
//!
//! The lowering runs once, over the finished representation, before emission. JVM spellings
//! (owners, descriptors, `access$` names) stay in this crate; the function it adds has no source
//! identity and no metadata, and a family's emission site reads it back through
//! [`GeneratedMembers`].

mod function_reference_bridges;

use krusty::fx_hash::HashMap;
use krusty::ir::{FunId, IrFile};

/// The functions this lowering added, by the declaration each one stands for.
#[derive(Default)]
pub(crate) struct GeneratedMembers {
    function_reference_bridges: HashMap<FunId, FunId>,
}

impl GeneratedMembers {
    /// Lower every generated member the file needs.
    pub(crate) fn lower(ir: &mut IrFile) -> Self {
        Self {
            function_reference_bridges: function_reference_bridges::lower(ir),
        }
    }

    /// Every function this lowering added. Each belongs to the class that declares its target,
    /// not to the file facade.
    pub(crate) fn functions(&self) -> impl Iterator<Item = FunId> + '_ {
        self.function_reference_bridges.values().copied()
    }

    /// The `access$…` bridge a callable reference to the static `target` calls, when it has one.
    pub(crate) fn function_reference_bridge(&self, target: FunId) -> Option<FunId> {
        self.function_reference_bridges.get(&target).copied()
    }
}
