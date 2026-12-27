//! The functions the compiled module itself declares, as a native plugin's handoff hook sees them.
//!
//! A call of one is no dependency call: it names a function of this file or of another source of
//! the module. The handoff answers which declaration such a call selected.

use crate::types::TypeName;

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
