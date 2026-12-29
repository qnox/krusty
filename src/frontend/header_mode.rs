//! kotlinc's header mode (`-Xheader-mode`): the compilation produces only the declarations a
//! module exposes, so FIR diagnostics are not collected at all. A file in this mode reports
//! nothing but the syntax errors the parser finds; a program with an unresolved type is not
//! diagnosed, and kotlinc then fails while serializing its metadata.

use crate::diag::{names, DiagnosticName};

/// Whether header mode keeps the diagnostic `name`: only the parser's syntax errors.
pub(crate) fn reported_in_header_mode(name: DiagnosticName) -> bool {
    name == names::SYNTAX
}
