//! A compiler-kind diagnostic reported against the first file at a source range, with no editor
//! range, identity or notes. The language server reports its own limits this way, and its tests
//! stand in for the compiler with the same shape.

use krusty::diag::{Diagnostic, DiagnosticKind, Severity, Span};

pub(super) fn compiler_diagnostic(
    severity: Severity,
    span: Span,
    message: impl Into<String>,
) -> Diagnostic {
    Diagnostic {
        subject: None,
        span,
        editor_span: None,
        severity,
        name: None,
        kind: DiagnosticKind::Compiler,
        msg: message.into(),
        identity: None,
        file: 0,
        notes: Vec::new(),
    }
}
