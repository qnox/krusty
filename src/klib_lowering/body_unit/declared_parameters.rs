//! What a serialized function declares about its value parameters.
//! The value parameters a serialized function declares, in the order its lowered function lists
//! them: where its vararg sits and which of them a call may leave to a default.

use crate::metadata::klib_ir::tree::KlibIrFunction;

/// The position of `declaration`'s vararg parameter among the parameters its lowered function
/// declares, in the order [`parameter_defaults`] lists them.
pub(super) fn parameter_vararg(declaration: &KlibIrFunction) -> Option<usize> {
    declaration
        .context_parameters
        .iter()
        .chain(&declaration.extension_receiver)
        .chain(&declaration.regular_parameters)
        .position(|parameter| parameter.vararg_element_type.is_some())
}

/// Whether each value parameter of `declaration`, in the order its lowered function declares
/// them, has a serialized default a call may leave it to.
pub(super) fn parameter_defaults(declaration: &KlibIrFunction) -> Vec<bool> {
    declaration
        .context_parameters
        .iter()
        .chain(&declaration.extension_receiver)
        .chain(&declaration.regular_parameters)
        .map(|parameter| parameter.default_value.is_some())
        .collect()
}
