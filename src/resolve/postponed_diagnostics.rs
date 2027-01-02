use crate::ast::ExprId;
use crate::diag::{DiagSink, Diagnostic, Severity, Span};
use crate::types::Ty;

/// An expression typed while a postponed call's variable was still open. A later recheck may
/// substitute that variable, but a relation the variable cannot satisfy is reported against the
/// open type (`MutableSet<uninferred E (of fun <E> buildSet)>`).
pub(super) struct OpenPostponedType {
    pub(super) ty: Ty,
    pub(super) owners: Vec<(&'static str, String)>,
}

/// Diagnostics from an open lambda-input probe that are not authoritative until the enclosing
/// statement either closes the input and rechecks the expression or finishes without doing so.
#[derive(Default)]
pub(super) struct PostponedDiagnostics {
    entries: Vec<(ExprId, Vec<Diagnostic>)>,
    captured: crate::fx_hash::HashSet<ExprId>,
    open_types: Vec<(ExprId, OpenPostponedType)>,
    /// Calls seen with a receiver still typed by a builder variable. A later recheck reads the
    /// variable's solution, but kotlinc completes such a call with the builder, not on its own.
    pub(super) builder_receiver_calls: std::cell::RefCell<crate::fx_hash::HashSet<ExprId>>,
}

impl PostponedDiagnostics {
    pub(super) fn was_captured(&self, key: ExprId) -> bool {
        self.captured.contains(&key)
    }

    pub(super) fn record_open_type(
        &mut self,
        expression: ExprId,
        ty: Ty,
        owners: Vec<(&'static str, String)>,
    ) {
        if let Some(recorded) = self
            .open_types
            .iter_mut()
            .find(|(candidate, _)| *candidate == expression)
        {
            recorded.1 = OpenPostponedType { ty, owners };
            return;
        }
        self.open_types
            .push((expression, OpenPostponedType { ty, owners }));
    }

    pub(super) fn open_type(&self, expression: ExprId) -> Option<&OpenPostponedType> {
        self.open_types
            .iter()
            .find(|(candidate, _)| *candidate == expression)
            .map(|(_, recorded)| recorded)
    }

    pub(super) fn capture_since(&mut self, key: ExprId, sink: &mut DiagSink, mark: usize) {
        let diagnostics = sink.diags.split_off(mark);
        if diagnostics.is_empty() {
            return;
        }
        if diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
        {
            self.captured.insert(key);
        }
        if self.entries.iter().any(|(candidate, _)| *candidate == key) {
            return;
        }
        self.entries.push((key, diagnostics));
    }

    /// Drop only the captured diagnostics that lie INSIDE one of `spans`, and return the rest to the
    /// sink at `mark` — the position they were taken from, so source order is preserved.
    ///
    /// A probe judges every argument, but only the lambda bodies were judged without their shape.
    /// An ordinary argument's error is authoritative: discarding the whole batch loses it, and a
    /// call that then selects through `Ty::Error` reports nothing at all.
    pub(super) fn discard_within(
        &mut self,
        key: ExprId,
        sink: &mut DiagSink,
        mark: usize,
        spans: &[Span],
    ) {
        let Some(index) = self
            .entries
            .iter()
            .position(|(candidate, _)| *candidate == key)
        else {
            return;
        };
        let (_, diagnostics) = self.entries.remove(index);
        let retained: Vec<Diagnostic> = diagnostics
            .into_iter()
            .filter(|diagnostic| {
                !spans
                    .iter()
                    .any(|span| diagnostic.span.lo >= span.lo && diagnostic.span.hi <= span.hi)
            })
            .collect();
        if retained.is_empty() {
            return;
        }
        if !retained
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
        {
            self.captured.remove(&key);
        }
        let mark = mark.min(sink.diags.len());
        sink.diags.splice(mark..mark, retained);
    }

    pub(super) fn discard(&mut self, key: ExprId) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|(candidate, _)| *candidate == key)
        {
            self.entries.remove(index);
        }
        self.captured.remove(&key);
    }

    /// `lambda` is about to be checked again from closed inputs: drop its verdict and every one
    /// inside `span`. A probe of an expression nested in it is captured under that expression.
    pub(super) fn supersede(&mut self, lambda: ExprId, file: u32, span: Span) {
        self.discard(lambda);
        let captured = &mut self.captured;
        self.entries.retain(|(key, diagnostics)| {
            let nested = diagnostics.iter().all(|diagnostic| {
                diagnostic.file == file
                    && diagnostic.span.lo >= span.lo
                    && diagnostic.span.hi <= span.hi
            });
            if nested {
                captured.remove(key);
            }
            !nested
        });
    }

    pub(super) fn contains(&self, sink: &DiagSink, file: u32, span: Span, message: &str) -> bool {
        sink.diags
            .iter()
            .chain(self.entries.iter().flat_map(|(_, diagnostics)| diagnostics))
            .any(|diagnostic| {
                diagnostic.file == file && diagnostic.span == span && diagnostic.msg == message
            })
    }

    pub(super) fn contains_error_in_span(&self, file: u32, span: Span) -> bool {
        self.entries
            .iter()
            .flat_map(|(_, diagnostics)| diagnostics)
            .any(|diagnostic| {
                diagnostic.severity == Severity::Error
                    && diagnostic.file == file
                    && diagnostic.span.lo >= span.lo
                    && diagnostic.span.hi <= span.hi
            })
    }

    pub(super) fn commit(&mut self, sink: &mut DiagSink) {
        for (_, diagnostics) in self.entries.drain(..) {
            sink.diags.extend(diagnostics);
        }
    }
}

impl super::Checker<'_> {
    pub(super) fn supersede_probe_verdicts(&mut self, lambda: ExprId) {
        let span = self.span(lambda);
        self.postponed_diagnostics
            .supersede(lambda, self.file_index, span);
    }
}
