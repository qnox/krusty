//! Read-only target views of the exact declaration entries common realization recorded.

use super::{ClassId, FunId, IrFile};
use crate::fx_hash::HashMap;

/// How a library function is bound to the Native runtime's C symbols.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimeBinding {
    /// The function has no body: it calls this runtime symbol, the receiver first.
    Entry(String),
    /// The runtime calls the function through this exported symbol, the receiver first.
    Export(String),
}

impl IrFile {
    /// Allocating and singleton entries, keyed by their realized function identity.
    pub fn construction_entries(&self) -> &HashMap<FunId, ClassId> {
        &self.construction_entries
    }

    /// Dispatching entries, keyed by the exact exported member declaration.
    pub fn dispatch_entries(&self) -> &HashMap<FunId, FunId> {
        &self.dispatch_entries
    }

    /// Enum initialization entries, keyed by the exact realized enum class.
    pub fn enum_initializers(&self) -> &HashMap<ClassId, FunId> {
        &self.enum_initializers
    }

    /// The static slot of the flag an enum's initializer sets once the enum is built, keyed by the
    /// exact realized enum class.
    pub fn enum_initialized_flags(&self) -> &HashMap<ClassId, u32> {
        &self.enum_initialized_flags
    }
}
