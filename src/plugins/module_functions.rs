//! The functions the compiled module itself declares, as a native plugin's handoff hook sees them.
//!
//! A call of one is no dependency call: it names a function of this file or of another source of
//! the module. The handoff answers which declaration such a call selected and which overloads the
//! module declares beside it, and writes the call of an overload the plugin chooses.

use crate::ir::CallableId;
use crate::types::{Ty, TypeName};

/// The module function a call selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleCallee<'a> {
    /// The package or classifier that declares it.
    pub owner: TypeName,
    /// Its Kotlin name.
    pub name: &'a str,
    /// Whether the call takes a dispatch or extension receiver.
    pub receiver: bool,
    pub inline: bool,
}

/// One top-level function the module declares, with no receiver and no type parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleOverload {
    pub target: CallableId,
    /// Its declared value parameters.
    pub params: Vec<Ty>,
    pub inline: bool,
}
