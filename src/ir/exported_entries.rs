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

/// A realized enum's initializer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumInitializer {
    /// The function that builds the enum.
    pub function: FunId,
    /// The static slot of the flag the function sets once the enum is built, so a backend that
    /// guards the initializer reads the flag by identity, not by its generated name (a user's
    /// top-level property can spell the same name).
    pub initialized_flag: u32,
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
    pub fn enum_initializers(&self) -> &HashMap<ClassId, EnumInitializer> {
        &self.enum_initializers
    }
}
