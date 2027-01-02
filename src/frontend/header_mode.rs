//! kotlinc's header mode (`-Xheader-mode`): the compilation produces only the declarations a
//! module exposes. FIR diagnostics are not collected, and the parser leaves block bodies out (see
//! `parser::file_features::header_mode`). What survives is the syntax errors and the JVM backend's checks over
//! the declarations (two functions with one JVM signature clash even though neither has a body).

use crate::diag::{names, DiagnosticName};

/// Whether header mode keeps the diagnostic `name`: the parser's syntax errors and the clashes
/// the JVM backend finds between declarations.
pub(crate) fn reported_in_header_mode(name: DiagnosticName) -> bool {
    [
        names::SYNTAX,
        names::CONFLICTING_JVM_DECLARATIONS,
        names::CONFLICTING_INHERITED_JVM_DECLARATIONS,
        names::ACCIDENTAL_OVERRIDE,
        names::ACCIDENTAL_OVERRIDE_CLASH_BY_JVM_SIGNATURE,
    ]
    .contains(&name)
}
