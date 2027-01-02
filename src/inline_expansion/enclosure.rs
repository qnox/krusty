//! The enclosing callable a default-argument expression of a declaration belongs to.

/// The enclosure of `enclosure`'s default-argument expressions: a function's or a constructor's
/// own default entry, and any other enclosure unchanged.
pub(crate) fn default_enclosure(
    enclosure: Option<crate::ir::IrEnclosure>,
) -> Option<crate::ir::IrEnclosure> {
    match enclosure {
        Some(crate::ir::IrEnclosure::Function(function)) => {
            Some(crate::ir::IrEnclosure::DefaultFunction(function))
        }
        Some(crate::ir::IrEnclosure::Constructor { class, ordinal }) => {
            Some(crate::ir::IrEnclosure::DefaultConstructor { class, ordinal })
        }
        other => other,
    }
}
