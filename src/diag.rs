//! Diagnostics: spans plus messages, with line/column rendering.

use std::borrow::Cow;

use crate::types::TypeName;

pub(crate) mod kotlinc_offsets;
pub(crate) mod line_breaks;
pub mod names;

pub use names::DiagnosticName;

pub use krusty_core::span::Span;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum DiagnosticKind {
    #[default]
    Compiler,
    IncompatibleEquality,
    ValReassignment,
    Inspection,
    /// An `expect`/`actual` actualization error. The reference compiler actualizes after its
    /// frontend has reported, so these follow every frontend diagnostic in its ledger, in the order
    /// actualization produced them rather than in source order.
    Actualization,
    /// A native compiler plugin's pass reports a construct it does not implement yet. The compile
    /// fails, but the source is valid: kotlinc compiles it, so a build can hand the module to
    /// kotlinc instead of failing. Never a kotlinc diagnostic.
    PluginRefusal,
    /// A broken compiler invariant: a phase found state an earlier phase guarantees it never
    /// sees. The message describes the compiler, not the source, and kotlinc has no factory for
    /// it, so it is never compared against a kotlinc diagnostic. Reported only through
    /// [`DiagSink::internal_error`], which keeps every such site greppable.
    InternalInvariant,
    /// An error kotlinc's backend lowering reports for source the frontend accepted
    /// (`staticCFunction` taking a capturing lambda). Its renderer prints the position and the
    /// message, then one line for each position the message lists, and no source excerpt.
    Lowering,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DiagnosticIdentity {
    ClassifierAccess {
        reference: Span,
        classifier: TypeName,
    },
    /// Resolution failure for one import occurrence. Pass 2 may enter the same file once per
    /// declaration group; the source occurrence, not its rendered message, identifies the one
    /// file-level diagnostic those entries share.
    ImportResolution { reference: Span },
    /// A type parameter whose upper bounds name one another. The source occurrence identifies the
    /// report however many times the declaration's bounds are resolved.
    CyclicUpperBound { reference: Span },
    /// A type parameter whose written upper bound is a disallowed array type.
    ArrayUpperBound { parameter: Span },
    /// A written upper bound that is an extension or contextual function type.
    ExtensionFunctionUpperBound { reference: Span },
    /// A classifier or typealias applied with the wrong number of type arguments. The source
    /// occurrence identifies the report however many times its declaration's types are resolved.
    TypeArgumentCount { reference: Span },
    /// One written parameter of an unshaped lambda may be reported by call rejection and by
    /// checking the lambda itself. The first surviving report gives the parameter's diagnostic.
    UninferrableLambdaParameter { lambda: Span, parameter: usize },
}

impl DiagnosticIdentity {
    pub fn classifier_access(reference: Span, classifier: TypeName) -> Self {
        Self::ClassifierAccess {
            reference,
            classifier,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    /// Compiler-facing source range.
    pub span: Span,
    /// Optional editor-facing source range.
    pub editor_span: Option<Span>,
    pub severity: Severity,
    /// kotlinc's name for this diagnostic, the identity `-Xwarning-level` selects. Diagnostics
    /// whose report does not name its kotlinc factory yet carry `None`.
    pub name: Option<DiagnosticName>,
    pub kind: DiagnosticKind,
    /// kotlinc's `renderMessage()`, which its renderers print as is beside the name and
    /// decapitalized without it ([`Diagnostic::message`]). Decapitalizing is idempotent, so a
    /// message written in its printed, lowercase form renders the same.
    pub msg: String,
    pub identity: Option<DiagnosticIdentity>,
    /// Index of the source file this diagnostic belongs to (into the driver's `files`/`sources`
    /// lists). Diagnostics are produced one file at a time, so the sink stamps each with the file
    /// currently being processed — without it, a multi-file compile renders every error against the
    /// wrong file's source (bogus line numbers, foreign types). Single-file callers leave it 0.
    pub file: u32,
    /// The positions a [`DiagnosticKind::Lowering`] message lists beneath its first line, each
    /// with its text; empty for every other diagnostic.
    pub notes: Vec<(Span, String)>,
}

/// How a named diagnostic is printed: by kotlinc's plain renderer, or with its name in front, as
/// `-Xrender-internal-diagnostic-names` asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DiagnosticNames {
    #[default]
    Hidden,
    Rendered,
}

/// The text kotlinc prints for a diagnostic message: `[NAME] message` when names are rendered,
/// otherwise the message decapitalized as its `PlainTextMessageRenderer` does. A diagnostic krusty
/// does not name yet prints decapitalized either way.
pub fn render_message<'m>(
    name: Option<DiagnosticName>,
    message: &'m str,
    names: DiagnosticNames,
) -> Cow<'m, str> {
    match (name, names) {
        (Some(name), DiagnosticNames::Rendered) => Cow::Owned(format!("[{name}] {message}")),
        _ => decapitalize_if_needed(message),
    }
}

/// kotlinc's `PlainTextMessageRenderer.decapitalizeIfNeeded`: lowercase the first ASCII letter,
/// unless the message starts with `Java` or `Kotlin` or with two uppercase letters.
pub fn decapitalize_if_needed(message: &str) -> Cow<'_, str> {
    let mut chars = message.chars();
    let (Some(first), second) = (chars.next(), chars.next()) else {
        return Cow::Borrowed(message);
    };
    if message.starts_with("Java")
        || message.starts_with("Kotlin")
        || (first.is_uppercase() && second.is_some_and(char::is_uppercase))
        || !first.is_ascii_uppercase()
    {
        return Cow::Borrowed(message);
    }
    let mut decapitalized = String::with_capacity(message.len());
    decapitalized.push(first.to_ascii_lowercase());
    decapitalized.push_str(&message[first.len_utf8()..]);
    Cow::Owned(decapitalized)
}

impl Diagnostic {
    /// The message as kotlinc prints it, with or without the diagnostic's name.
    pub fn message(&self, names: DiagnosticNames) -> Cow<'_, str> {
        render_message(self.name, &self.msg, names)
    }
}

/// One kotlinc factory's report: its name and its rendered `renderMessage()`. A wording function
/// that renders a factory's message returns it named, so its report cannot lose the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedMessage {
    pub name: DiagnosticName,
    pub message: String,
}

/// kotlinc's `UNSUPPORTED_FEATURE` for a construct that needs the language feature `name`, or
/// `None` when `features` enable it ([`crate::features::LangFeatures::unsupported_message`]).
pub fn unsupported_feature(
    features: &crate::features::LangFeatures,
    feature: &str,
) -> Option<NamedMessage> {
    features
        .unsupported_message(feature)
        .map(|message| NamedMessage {
            name: names::UNSUPPORTED_FEATURE,
            message,
        })
}

/// A diagnostic's message and, when its report names it, kotlinc's name for it.
pub struct Finding {
    pub name: Option<DiagnosticName>,
    pub message: String,
}

impl From<String> for Finding {
    fn from(message: String) -> Self {
        Self {
            name: None,
            message,
        }
    }
}

impl From<NamedMessage> for Finding {
    fn from(report: NamedMessage) -> Self {
        Self {
            name: Some(report.name),
            message: report.message,
        }
    }
}

impl NamedMessage {
    /// The text kotlinc prints for this message ([`render_message`]).
    pub fn printed(&self, names: DiagnosticNames) -> Cow<'_, str> {
        render_message(Some(self.name), &self.message, names)
    }
}

/// A diagnostic about the compilation's configuration rather than a source position. It is reported
/// as a warning; `-Xwarning-level` may promote it to an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDiagnostic {
    pub name: DiagnosticName,
    pub severity: Severity,
    /// kotlinc's `renderMessage()`.
    pub message: String,
}

impl ModuleDiagnostic {
    pub fn message(&self, names: DiagnosticNames) -> Cow<'_, str> {
        render_message(Some(self.name), &self.message, names)
    }
}

#[derive(Default)]
pub struct DiagSink {
    pub diags: Vec<Diagnostic>,
    /// The file index stamped onto subsequent diagnostics. The driver/front-end sets this before
    /// processing each file (see `set_file`); it stays 0 for the single-file box/test harness.
    current_file: u32,
    /// When present, this semantic operation owns diagnostics only inside these source ranges.
    /// Pass-1 retained-fragment preparation uses this while traversing lexical containers whose
    /// ordinary expressions are authoritative only in Pass 2.
    authoritative_ranges: Option<Vec<Span>>,
    /// The files compiled in kotlinc's header mode, which collects no FIR diagnostic: only
    /// syntax errors survive (see [`crate::frontend::header_mode`]).
    header_mode_files: Vec<u32>,
    /// Diagnostics about the compilation's configuration rather than a source position, such as
    /// an unresolved `-opt-in` marker. Each message is kept once, in first-report order.
    pub module_diagnostics: Vec<ModuleDiagnostic>,
    /// Errors about the module as a whole rather than a source position, such as two files of one
    /// JVM multifile class declaring the same method. They render last, unlocated, as kotlinc
    /// reports its backend's module-wide errors.
    pub module_errors: Vec<String>,
    /// The module already had errors when this sink was split off for one source file. They live
    /// in the module's sink, and this one still answers that the compilation has failed.
    earlier_errors: bool,
    /// Pass-1 failures that recorded no source diagnostic of their own. A failure that a source
    /// error explains stays silent; when none does, `report_unexplained_failures` names each one
    /// so the compilation never fails without saying where.
    unexplained_failures: Vec<UnexplainedFailure>,
}

struct UnexplainedFailure {
    file: u32,
    span: Span,
    reason: String,
}

impl DiagSink {
    pub fn new() -> DiagSink {
        DiagSink {
            diags: Vec::new(),
            current_file: 0,
            authoritative_ranges: None,
            header_mode_files: Vec::new(),
            module_diagnostics: Vec::new(),
            module_errors: Vec::new(),
            earlier_errors: false,
            unexplained_failures: Vec::new(),
        }
    }

    /// An empty sink for source file `file` of this module. It reports that the compilation has
    /// errors whenever this one does now, so a file is checked the same whether its diagnostics
    /// land here directly or are taken over with [`Self::absorb`].
    pub(crate) fn for_source(&self, file: u32) -> DiagSink {
        DiagSink {
            current_file: file,
            header_mode_files: self.header_mode_files.clone(),
            earlier_errors: self.has_errors(),
            ..DiagSink::new()
        }
    }

    /// Take over everything `source` has reported since it was split off or last absorbed, in
    /// report order, and leave it empty and aware of the errors the module now has.
    pub(crate) fn absorb(&mut self, source: &mut DiagSink) {
        self.diags.append(&mut source.diags);
        for diagnostic in source.module_diagnostics.drain(..) {
            if !self.module_diagnostics.contains(&diagnostic) {
                self.module_diagnostics.push(diagnostic);
            }
        }
        self.module_errors.append(&mut source.module_errors);
        for failure in std::mem::take(&mut source.unexplained_failures) {
            self.record_unexplained_failure(failure.file, failure.span, failure.reason);
        }
        source.earlier_errors = self.has_errors();
    }

    /// Remember that Pass 1 gave up at `span` of `file` without reporting why.
    pub fn record_unexplained_failure(&mut self, file: u32, span: Span, reason: impl Into<String>) {
        let reason = reason.into();
        if !self
            .unexplained_failures
            .iter()
            .any(|known| known.file == file && known.span == span && known.reason == reason)
        {
            self.unexplained_failures
                .push(UnexplainedFailure { file, span, reason });
        }
    }

    /// Report every recorded unexplained failure, unless a source error already explains the
    /// compilation's failure. Returns whether anything was reported.
    pub fn report_unexplained_failures(&mut self) -> bool {
        if self.has_errors() {
            self.unexplained_failures.clear();
            return false;
        }
        let failures = std::mem::take(&mut self.unexplained_failures);
        let reported = !failures.is_empty();
        let restore = self.current_file;
        for failure in failures {
            self.current_file = failure.file;
            self.internal_error(failure.span, format!("internal error: {}", failure.reason));
        }
        self.current_file = restore;
        reported
    }

    /// Report a warning about the module's configuration, once however many units report it.
    pub fn module_warning(&mut self, name: DiagnosticName, message: impl Into<String>) {
        let warning = ModuleDiagnostic {
            name,
            severity: Severity::Warning,
            message: message.into(),
        };
        if !self.module_diagnostics.contains(&warning) {
            self.module_diagnostics.push(warning);
        }
    }

    /// Report an error about the module as a whole, in report order.
    pub fn module_error(&mut self, message: impl Into<String>) {
        self.module_errors.push(message.into());
    }

    /// How many errors the module reports, located and unlocated.
    pub fn error_count(&self) -> usize {
        self.diags
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .count()
            + self
                .module_diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity == Severity::Error)
                .count()
            + self.module_errors.len()
    }

    /// Compile `file` in kotlinc's header mode from now on.
    pub(crate) fn enter_header_mode(&mut self, file: u32) {
        if !self.header_mode_files.contains(&file) {
            self.header_mode_files.push(file);
        }
    }

    /// Header mode collects no FIR diagnostic: a named diagnostic of the current file survives
    /// only when it is a syntax error. A diagnostic without a name has not been classified, so it
    /// stays.
    fn hidden_by_header_mode(&self, name: Option<DiagnosticName>) -> bool {
        self.header_mode_files.contains(&self.current_file)
            && name.is_some_and(|name| !crate::frontend::header_mode::reported_in_header_mode(name))
    }

    fn accepts(&self, span: Span) -> bool {
        self.authoritative_ranges.as_ref().is_none_or(|ranges| {
            ranges
                .iter()
                .any(|range| range.lo <= span.lo && span.hi <= range.hi)
        })
    }

    /// Run one semantic operation with diagnostic ownership restricted to `ranges`.
    ///
    /// This is not error recovery: diagnostics outside the ranges belong to another phase and are
    /// never inserted. Nested ownership scopes intersect naturally because an inner operation may
    /// only narrow the outer operation's ranges.
    pub(crate) fn with_authoritative_ranges<R>(
        &mut self,
        ranges: &[Span],
        operation: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prior = self.authoritative_ranges.take();
        let selected = match prior.as_ref() {
            Some(outer) => outer
                .iter()
                .flat_map(|candidate| {
                    ranges.iter().filter_map(|range| {
                        let lo = candidate.lo.max(range.lo);
                        let hi = candidate.hi.min(range.hi);
                        (lo <= hi).then_some(Span::new(lo, hi))
                    })
                })
                .collect(),
            None => ranges.to_vec(),
        };
        self.authoritative_ranges = Some(selected);
        let result = operation(self);
        self.authoritative_ranges = prior;
        result
    }

    /// Stamp subsequent diagnostics as belonging to file `index` (the front-end calls this at the
    /// start of each per-file pass so errors carry their true origin in a multi-file compile).
    pub fn set_file(&mut self, index: u32) {
        self.current_file = index;
    }

    pub fn current_file(&self) -> u32 {
        self.current_file
    }

    pub fn error(&mut self, span: Span, msg: impl Into<String>) {
        self.error_kind(span, DiagnosticKind::Compiler, msg);
    }

    /// Report a broken compiler invariant ([`DiagnosticKind::InternalInvariant`]). The compile
    /// fails like any error, but the report names no kotlinc factory because the source is not at
    /// fault. User-facing reports go through [`Self::error_named`] or [`Self::report_error`].
    pub fn internal_error(&mut self, span: Span, msg: impl Into<String>) {
        self.error_kind(span, DiagnosticKind::InternalInvariant, msg);
    }

    /// Report a grammar error under kotlinc's `SYNTAX`, the name every parser and lexer error of
    /// its PSI carries. `msg` is the parser's description of what was expected.
    pub fn syntax_error(&mut self, span: Span, msg: impl Into<String>) {
        self.error_named(span, names::SYNTAX, msg);
    }

    /// Report a diagnostic that does not fail the compilation.
    pub fn warning(&mut self, span: Span, msg: impl Into<String>) {
        self.push_warning(span, None, msg.into());
    }

    /// Report a warning under its kotlinc name, which `-Xwarning-level` can configure. `msg` is
    /// kotlinc's `renderMessage()`.
    pub fn warning_named(&mut self, span: Span, name: DiagnosticName, msg: impl Into<String>) {
        self.push_warning(span, Some(name), msg.into());
    }

    fn push_warning(&mut self, span: Span, name: Option<DiagnosticName>, msg: String) {
        if !self.accepts(span) || self.hidden_by_header_mode(name) {
            return;
        }
        self.diags.push(Diagnostic {
            span,
            editor_span: None,
            severity: Severity::Warning,
            name,
            kind: DiagnosticKind::Compiler,
            msg,
            identity: None,
            file: self.current_file,
            notes: Vec::new(),
        });
    }

    /// Report a factory's error under its name.
    pub fn report_error(&mut self, span: Span, report: NamedMessage) {
        self.error_named(span, report.name, report.message);
    }

    /// Report an error under the name its finding carries, or unnamed.
    pub fn report_finding(&mut self, span: Span, finding: Finding) {
        match finding.name {
            Some(name) => self.error_named(span, name, finding.message),
            None => self.error(span, finding.message),
        }
    }

    /// Report an error under its kotlinc name. `msg` is kotlinc's `renderMessage()`.
    pub fn error_named(&mut self, span: Span, name: DiagnosticName, msg: impl Into<String>) {
        if !self.accepts(span) || self.hidden_by_header_mode(Some(name)) {
            return;
        }
        self.diags.push(Diagnostic {
            span,
            editor_span: None,
            severity: Severity::Error,
            name: Some(name),
            kind: DiagnosticKind::Compiler,
            msg: msg.into(),
            identity: None,
            file: self.current_file,
            notes: Vec::new(),
        });
    }

    /// Report what a frontend plugin checker found: a refusal when the plugin does not implement
    /// the construct yet, an ordinary error when the source is invalid under the plugin's rules.
    pub fn frontend_plugin_diagnostic(
        &mut self,
        diagnostic: crate::plugins::FrontendPluginDiagnostic,
    ) {
        let kind = if diagnostic.refusal {
            DiagnosticKind::PluginRefusal
        } else {
            DiagnosticKind::Compiler
        };
        self.error_kind(diagnostic.span, kind, diagnostic.message);
    }

    /// Whether the compilation failed, and every error it reports is a plugin refusal: the source
    /// is valid, and what failed is a native plugin pass that does not implement it yet.
    pub fn failed_only_on_plugin_refusals(&self) -> bool {
        self.module_errors.is_empty()
            && !self
                .module_diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            && self.diags.iter().any(|d| d.severity == Severity::Error)
            && self
                .diags
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .all(|d| d.kind == DiagnosticKind::PluginRefusal)
    }

    pub fn error_kind(&mut self, span: Span, kind: DiagnosticKind, msg: impl Into<String>) {
        self.push_error_of_kind(span, kind, None, msg.into());
    }

    /// [`Self::error_kind`] under its kotlinc name. `msg` is kotlinc's `renderMessage()`.
    pub fn error_named_kind(
        &mut self,
        span: Span,
        kind: DiagnosticKind,
        name: DiagnosticName,
        msg: impl Into<String>,
    ) {
        self.push_error_of_kind(span, kind, Some(name), msg.into());
    }

    fn push_error_of_kind(
        &mut self,
        span: Span,
        kind: DiagnosticKind,
        name: Option<DiagnosticName>,
        msg: String,
    ) {
        if !self.accepts(span) || self.hidden_by_header_mode(name) {
            return;
        }
        crate::trace_compiler!(
            "diagnostic",
            "file={} span={span:?} kind={kind:?} message={msg}",
            self.current_file,
        );
        self.diags.push(Diagnostic {
            span,
            editor_span: None,
            severity: Severity::Error,
            name,
            kind,
            msg,
            identity: None,
            file: self.current_file,
            notes: Vec::new(),
        });
    }

    /// Report an error from kotlinc's backend lowering ([`DiagnosticKind::Lowering`]): `msg`, then
    /// `notes`, each a source position with its text.
    pub fn lowering_error(
        &mut self,
        span: Span,
        msg: impl Into<String>,
        notes: Vec<(Span, String)>,
    ) {
        if !self.accepts(span) {
            return;
        }
        self.diags.push(Diagnostic {
            span,
            editor_span: None,
            severity: Severity::Error,
            name: None,
            kind: DiagnosticKind::Lowering,
            msg: msg.into(),
            identity: None,
            file: self.current_file,
            notes,
        });
    }

    pub fn error_with_identity(
        &mut self,
        span: Span,
        identity: DiagnosticIdentity,
        msg: impl Into<String>,
    ) {
        self.error_with(span, None, Some(identity), msg);
    }

    /// Report an error under its kotlinc name and with the identity that deduplicates it, each
    /// where the report has one.
    pub fn error_with(
        &mut self,
        span: Span,
        name: Option<DiagnosticName>,
        identity: Option<DiagnosticIdentity>,
        msg: impl Into<String>,
    ) {
        if !self.accepts(span) || self.hidden_by_header_mode(name) {
            return;
        }
        let msg = msg.into();
        crate::trace_compiler!(
            "diagnostic",
            "file={} span={span:?} kind={:?} name={name:?} identity={identity:?} message={msg}",
            self.current_file,
            DiagnosticKind::Compiler,
        );
        self.diags.push(Diagnostic {
            span,
            editor_span: None,
            severity: Severity::Error,
            name,
            kind: DiagnosticKind::Compiler,
            msg,
            identity,
            file: self.current_file,
            notes: Vec::new(),
        });
    }

    pub fn error_with_editor_span(
        &mut self,
        span: Span,
        editor_span: Span,
        finding: impl Into<Finding>,
    ) {
        let Finding { name, message: msg } = finding.into();
        if !self.accepts(span) || self.hidden_by_header_mode(name) {
            return;
        }
        crate::trace_compiler!(
            "diagnostic",
            "file={} span={span:?} editor_span={editor_span:?} kind={:?} name={name:?} message={msg}",
            self.current_file,
            DiagnosticKind::Compiler,
        );
        self.diags.push(Diagnostic {
            span,
            editor_span: Some(editor_span),
            severity: Severity::Error,
            name,
            kind: DiagnosticKind::Compiler,
            msg,
            identity: None,
            file: self.current_file,
            notes: Vec::new(),
        });
    }

    pub fn collapse_duplicates(&mut self) {
        self.collapse_duplicates_from(0);
    }

    pub(crate) fn collapse_duplicates_from(&mut self, start: usize) {
        let start = start.min(self.diags.len());
        let mut tail = self.diags.split_off(start);
        let mut seen =
            crate::fx_hash::HashSet::with_capacity_and_hasher(tail.len(), Default::default());
        let mut seen_identities = crate::fx_hash::HashSet::default();
        tail.retain(|diagnostic| {
            if let Some(identity) = diagnostic.identity {
                seen_identities.insert((
                    diagnostic.file,
                    diagnostic.severity,
                    diagnostic.name,
                    diagnostic.kind,
                    identity,
                ))
            } else {
                seen.insert((
                    diagnostic.file,
                    diagnostic.span,
                    diagnostic.editor_span,
                    diagnostic.severity,
                    diagnostic.name,
                    diagnostic.kind,
                    diagnostic.msg.clone(),
                ))
            }
        });
        self.diags.extend(tail);
    }

    /// Order the diagnostics from `start` by where they start, so one call's diagnostics read as
    /// kotlinc lists them whichever check found them first. The stable sort keeps production order
    /// for diagnostics that start at the same offset.
    pub(crate) fn sort_source_order_from(&mut self, start: usize) {
        let start = start.min(self.diags.len());
        self.diags[start..].sort_by_key(|diagnostic| (diagnostic.file, diagnostic.span.lo));
    }

    /// Restore source order after diagnostics from multiple semantic phases have been merged.
    /// Kotlinc orders diagnostics at the same range by factory name. If a factory has no name yet,
    /// keep the range's existing order. Actualization diagnostics keep their later-phase order.
    pub(crate) fn sort_source_order(&mut self) {
        let source_key = |diagnostic: &Diagnostic| match diagnostic.kind {
            DiagnosticKind::Actualization => (1, 0, 0, 0),
            _ => (0, diagnostic.file, diagnostic.span.lo, diagnostic.span.hi),
        };
        self.diags.sort_by_key(source_key);
        for at_range in self
            .diags
            .chunk_by_mut(|left, right| source_key(left) == source_key(right))
        {
            if at_range.len() > 1
                && at_range[0].kind != DiagnosticKind::Actualization
                && at_range.iter().all(|diagnostic| diagnostic.name.is_some())
            {
                at_range.sort_by_key(|diagnostic| diagnostic.name.map(DiagnosticName::as_str));
            }
        }
    }

    /// Keep the errors alone: kotlinc reports no warning of a compilation that failed, unless
    /// `-Xreport-all-warnings` asks for them.
    pub fn retain_errors(&mut self) {
        self.diags
            .retain(|diagnostic| diagnostic.severity == Severity::Error);
        self.module_diagnostics
            .retain(|diagnostic| diagnostic.severity == Severity::Error);
    }

    pub fn has_errors(&self) -> bool {
        self.earlier_errors
            || !self.module_errors.is_empty()
            || self.diags.iter().any(|d| d.severity == Severity::Error)
            || self
                .module_diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
    }

    /// Render `path:line:col: severity: msg` lines against the original source. Single-file callers:
    /// every diagnostic is rendered against `src` (its file index is assumed 0).
    pub fn render(&self, path: &str, src: &str) -> String {
        let mut out = String::new();
        for d in &self.diags {
            out.push_str(&render_one(d, path, src, DiagnosticNames::Hidden));
        }
        for error in &self.module_errors {
            out.push_str("error: ");
            out.push_str(&decapitalize_if_needed(error));
            out.push('\n');
        }
        out
    }

    /// Render every diagnostic against ITS OWN source file (by `Diagnostic::file`), once. `files` is
    /// the driver's parallel `(path, source)` list. A diagnostic whose file index is out of range
    /// (defensive) falls back to the first file. This is the multi-file-correct renderer.
    pub fn render_all(&self, files: &[(&str, &str)], names: DiagnosticNames) -> String {
        let mut out = String::new();
        for diagnostic in &self.module_diagnostics {
            out.push_str(severity_word(diagnostic.severity));
            out.push_str(": ");
            out.push_str(&diagnostic.message(names));
            out.push('\n');
        }
        for d in in_source_path_order(&self.diags, files) {
            let (path, src) = files
                .get(d.file as usize)
                .copied()
                .or_else(|| files.first().copied())
                .unwrap_or(("<unknown>", ""));
            out.push_str(&render_one(d, path, src, names));
        }
        for error in &self.module_errors {
            out.push_str("error: ");
            out.push_str(&decapitalize_if_needed(error));
            out.push('\n');
        }
        out
    }
}

/// The diagnostics as kotlinc lists them: by their file's path, one file's in the order they
/// stand. The path is the absolute one with `.` and `..` folded, symlinks unresolved, compared as
/// Java compares strings.
fn in_source_path_order<'a>(
    diagnostics: &'a [Diagnostic],
    files: &[(&str, &str)],
) -> Vec<&'a Diagnostic> {
    let directory = std::env::current_dir().unwrap_or_default();
    let paths = files
        .iter()
        .map(|(path, _)| {
            let absolute = directory.join(path);
            crate::source::folded_path(&absolute.to_string_lossy())
                .to_string_lossy()
                .encode_utf16()
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut ordered = diagnostics.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|d| paths.get(d.file as usize).or_else(|| paths.first()));
    ordered
}

fn render_one(d: &Diagnostic, path: &str, src: &str, names: DiagnosticNames) -> String {
    let (line, col) = line_col(src, d.span.lo);
    let sev = severity_word(d.severity);
    let mut out = format!("{path}:{line}:{col}: {sev}: {}\n", d.message(names));
    if d.kind == DiagnosticKind::Lowering {
        for (span, text) in &d.notes {
            let (line, col) = line_col(src, span.lo);
            out.push_str(&format!("    {path}:{line}:{col}: {text}\n"));
        }
        return out;
    }
    out.push_str(&source_excerpt(src, d.span));
    out
}

/// kotlinc's plain renderer prints the line a diagnostic starts on beneath its message, then a
/// run of carets under its range: one caret per UTF-16 unit of a range that ends on that line, a
/// single caret for an empty range or one that continues onto later lines. Columns count UTF-16
/// units, as they do for the `line:column` prefix, and the indent is spaces even under a tab. A
/// leading U+FEFF is not part of that line. A diagnostic on an empty line has no excerpt.
fn source_excerpt(src: &str, span: Span) -> String {
    let mut lo = char_boundary_at_or_before(src, span.lo as usize);
    let starts = line_breaks::line_starts(src);
    let mut start = starts[starts.partition_point(|&start| start as usize <= lo) - 1] as usize;
    let end = src[lo..].find(['\n', '\r']).map_or(src.len(), |at| lo + at);
    // kotlinc ignores a leading U+FEFF. The column already excludes it; the excerpt and the
    // caret indent must too, or the underline sits one visible column too far right.
    if start == 0 && src.starts_with('\u{feff}') {
        start += '\u{feff}'.len_utf8();
        lo = lo.max(start);
    }
    if start >= end {
        return String::new();
    }
    let units = |text: &str| text.chars().map(char::len_utf16).sum::<usize>();
    let hi = span.hi as usize;
    let width = if hi <= end {
        units(&src[lo..char_boundary_at_or_before(src, hi).max(lo)]).max(1)
    } else {
        1
    };
    format!(
        "{}\n{}{}\n",
        &src[start..end],
        " ".repeat(units(&src[start..lo])),
        "^".repeat(width)
    )
}

/// A byte offset into `src` moved back onto a character boundary. A span synthesized from a name's
/// length rather than from source text can end inside a multi-byte character.
fn char_boundary_at_or_before(src: &str, offset: usize) -> usize {
    let mut at = offset.min(src.len());
    while !src.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn severity_word(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// 1-based line and column for a byte offset. The column counts UTF-16 units from the line's
/// start, as kotlinc's does.
pub fn line_col(src: &str, offset: u32) -> (usize, usize) {
    let off = offset.min(src.len() as u32);
    let starts = line_breaks::line_starts(src);
    let line = starts.partition_point(|&start| start <= off);
    let mut text = &src.as_bytes()[starts[line - 1] as usize..off as usize];
    // kotlinc ignores a leading U+FEFF and gives it no column. A mark later in the file is text.
    if line == 1 && src.starts_with('\u{feff}') {
        text = text.get('\u{feff}'.len_utf8()..).unwrap_or(&[]);
    }
    // One column per UTF-16 unit: a continuation byte adds none, and a four-byte sequence (its
    // lead byte is `0xF0..`) is a surrogate pair.
    let col = text
        .iter()
        .filter(|&&b| b & 0xC0 != 0x80)
        .map(|&b| if b >= 0xF0 { 2 } else { 1 })
        .sum::<usize>();
    (line, col + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unexplained_failures_are_reported_once_in_record_order_when_no_error_exists() {
        let mut sink = DiagSink::new();
        sink.record_unexplained_failure(2, Span::new(4, 9), "first");
        sink.record_unexplained_failure(2, Span::new(4, 9), "first");
        sink.record_unexplained_failure(0, Span::new(1, 2), "second");
        sink.set_file(7);

        assert!(sink.report_unexplained_failures());

        let reported = sink
            .diags
            .iter()
            .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            reported,
            [
                (2, Span::new(4, 9), "internal error: first"),
                (0, Span::new(1, 2), "internal error: second"),
            ]
        );
        assert!(!sink.report_unexplained_failures());
        assert_eq!(sink.diags.len(), 2);
    }

    #[test]
    fn unexplained_failures_stay_silent_beside_a_source_error() {
        let mut sink = DiagSink::new();
        sink.record_unexplained_failure(0, Span::new(1, 2), "hidden");
        sink.error(Span::new(5, 6), "real error");

        assert!(!sink.report_unexplained_failures());

        assert_eq!(sink.diags.len(), 1);
        assert_eq!(sink.diags[0].msg, "real error");
        assert!(!sink.report_unexplained_failures());
        assert_eq!(sink.diags.len(), 1);
    }

    #[test]
    fn an_excerpt_omits_a_leading_byte_order_mark() {
        let src = "\u{feff}val top: Any = this\n";
        let at = '\u{feff}'.len_utf8() as u32 + "val top: Any = ".len() as u32;
        assert_eq!(
            rendered(src, at, at + 4),
            "F.kt:1:16: error: boom\nval top: Any = this\n               ^^^^\n"
        );
        let later = "val\n\u{feff}";
        let offset = u32::try_from(later.find('\u{feff}').expect("mark")).expect("offset");
        assert_eq!(
            rendered(later, offset, offset + 3),
            "F.kt:2:1: error: boom\n\u{feff}\n^\n"
        );
    }

    #[test]
    fn line_col_ignores_a_leading_byte_order_mark() {
        let src = "\u{feff}val";
        let bom = '\u{feff}'.len_utf8() as u32;
        assert_eq!(line_col(src, bom), (1, 1));
        assert_eq!(line_col(src, bom + 1), (1, 2));
        let later = "val\n\u{feff}";
        let offset = u32::try_from(later.find('\u{feff}').expect("mark")).expect("offset");
        assert_eq!(line_col(later, offset), (2, 1));
    }

    #[test]
    fn line_col_basic() {
        let src = "ab\ncde\nf";
        assert_eq!(line_col(src, 0), (1, 1));
        assert_eq!(line_col(src, 1), (1, 2));
        assert_eq!(line_col(src, 3), (2, 1)); // 'c'
        assert_eq!(line_col(src, 7), (3, 1)); // 'f'
    }

    #[test]
    fn line_col_counts_every_kotlinc_line_break() {
        let src = "a\rbc\r\nd";
        assert_eq!(line_col(src, 2), (2, 1)); // `b`, after a lone `\r`
        assert_eq!(line_col(src, 3), (2, 2));
        assert_eq!(line_col(src, 6), (3, 1)); // `d`, after `\r\n`
    }

    #[test]
    fn render_includes_location() {
        let mut s = DiagSink::new();
        s.error(Span::new(3, 4), "boom");
        let r = s.render("X.kt", "ab\ncde");
        assert!(r.contains("X.kt:2:1: error: boom"), "got: {r}");
        assert!(s.has_errors());
    }

    #[test]
    fn identical_diagnostics_collapse() {
        let mut s = DiagSink::new();
        s.error(Span::new(3, 4), "boom");
        s.error(Span::new(3, 4), "boom");
        s.error(Span::new(5, 6), "boom");
        s.error(Span::new(3, 4), "other");
        s.set_file(1);
        s.error(Span::new(3, 4), "boom");

        s.collapse_duplicates();

        assert_eq!(s.diags.len(), 4, "{:?}", s.diags);
    }

    #[test]
    fn kotlinc_name_is_part_of_duplicate_identity() {
        let mut s = DiagSink::new();
        let span = Span::new(3, 4);
        s.warning(span, "same rendering");
        s.warning_named(span, names::DEPRECATION, "same rendering");

        s.collapse_duplicates();

        assert_eq!(s.diags.len(), 2, "{:?}", s.diags);
        assert_eq!(s.diags[0].name, None);
        assert_eq!(s.diags[1].name, Some(names::DEPRECATION));
    }

    #[test]
    fn an_internal_error_fails_the_compile_without_a_kotlinc_name() {
        let mut s = DiagSink::new();
        s.internal_error(
            Span::new(1, 2),
            "class storage has no checked classifier owner",
        );

        assert!(s.has_errors());
        assert_eq!(s.diags.len(), 1);
        assert_eq!(s.diags[0].kind, DiagnosticKind::InternalInvariant);
        assert_eq!(s.diags[0].name, None);
        assert_eq!(s.diags[0].severity, Severity::Error);
    }

    #[test]
    fn semantic_identity_collapse_preserves_first_spelling() {
        let mut s = DiagSink::new();
        let identity = DiagnosticIdentity::ClassifierAccess {
            reference: Span::new(3, 4),
            classifier: crate::types::type_name("scope/Classifier"),
        };
        s.error_with_identity(Span::new(3, 4), identity, "cannot access 'Alias'");
        s.error_with_identity(
            Span::new(3, 4),
            identity,
            "cannot access 'scope.Classifier'",
        );
        s.error_with_identity(
            Span::new(5, 6),
            DiagnosticIdentity::ClassifierAccess {
                reference: Span::new(5, 6),
                classifier: crate::types::type_name("scope/Classifier"),
            },
            "cannot access 'SecondAlias'",
        );

        s.collapse_duplicates();

        assert_eq!(s.diags.len(), 2);
        assert_eq!(s.diags[0].msg, "cannot access 'Alias'");
        assert_eq!(s.diags[1].msg, "cannot access 'SecondAlias'");
    }

    #[test]
    fn ranged_collapse_preserves_existing_diagnostics() {
        let mut s = DiagSink::new();
        s.error(Span::new(3, 4), "boom");
        s.error(Span::new(3, 4), "boom");
        let start = s.diags.len();
        s.error(Span::new(5, 6), "later");
        s.error(Span::new(5, 6), "later");

        s.collapse_duplicates_from(start);

        assert_eq!(s.diags.len(), 3);
    }

    #[test]
    fn render_all_attributes_each_diag_to_its_own_file() {
        // Two files; an error in each. `render_all` must render each against ITS OWN source — not the
        // whole list against every file (the multi-file mis-attribution bug).
        let mut s = DiagSink::new();
        s.set_file(0);
        s.error(Span::new(0, 1), "in A"); // offset 0 → A.kt:1:1
        s.set_file(1);
        s.error(Span::new(4, 5), "in B"); // offset 4 → line 2 of B's source
        let files = [("A.kt", "xyz"), ("B.kt", "ab\ncde")];
        let r = s.render_all(&files, DiagnosticNames::Hidden);
        assert!(r.contains("A.kt:1:1: error: in A"), "got: {r}");
        assert!(r.contains("B.kt:2:2: error: in B"), "got: {r}");
        // Each diagnostic is followed by its own line and marker; nothing is duplicated.
        assert_eq!(
            r,
            "A.kt:1:1: error: in A\nxyz\n^\nB.kt:2:2: error: in B\ncde\n ^\n"
        );
    }

    fn rendered(src: &str, lo: u32, hi: u32) -> String {
        let mut sink = DiagSink::new();
        sink.error(Span::new(lo, hi), "boom");
        sink.render_all(&[("F.kt", src)], DiagnosticNames::Hidden)
    }

    #[test]
    fn underlines_a_range_on_one_line_with_a_caret_per_unit() {
        assert_eq!(
            rendered("val x = foo\n", 8, 11),
            "F.kt:1:9: error: boom\nval x = foo\n        ^^^\n"
        );
    }

    #[test]
    fn an_empty_range_and_one_that_spans_lines_get_a_single_caret() {
        assert_eq!(
            rendered("fun a() {\n", 9, 9),
            "F.kt:1:10: error: boom\nfun a() {\n         ^\n"
        );
        assert_eq!(
            rendered("val f = {\n  1\n}\n", 8, 17),
            "F.kt:1:9: error: boom\nval f = {\n        ^\n"
        );
    }

    #[test]
    fn columns_count_utf16_units_and_a_tab_indents_with_a_space() {
        // `é` is one unit and `😀` two, so `+` is column 14 although it is byte 17.
        let src = "val é = \"😀\" + 2\n";
        let at = src.find('+').unwrap() as u32;
        assert_eq!(
            rendered(src, at, at + 1),
            "F.kt:1:14: error: boom\nval é = \"😀\" + 2\n             ^\n"
        );
        assert_eq!(
            rendered("\tval x = 1\n", 9, 10),
            "F.kt:1:10: error: boom\n\tval x = 1\n         ^\n"
        );
    }

    #[test]
    fn a_diagnostic_on_an_empty_line_has_no_excerpt() {
        assert_eq!(rendered("\n", 0, 0), "F.kt:1:1: error: boom\n");
    }

    #[test]
    fn a_line_ending_is_not_part_of_the_excerpt() {
        assert_eq!(
            rendered("fun b() = zzz\r\nfun c()\r\n", 10, 13),
            "F.kt:1:11: error: boom\nfun b() = zzz\n          ^^^\n"
        );
    }

    #[test]
    fn a_lone_carriage_return_starts_the_excerpt_line() {
        // kotlinc reads a lone `\r` as a line break, so `c` is on line 2 at column 2.
        assert_eq!(rendered("a\rbc", 3, 4), "F.kt:2:2: error: boom\nbc\n ^\n");
    }

    #[test]
    fn an_excerpt_span_ending_inside_a_multibyte_character_stays_on_its_boundary() {
        // `é` is two bytes: a span synthesized as one byte wide ends inside it.
        let mut s = DiagSink::new();
        s.warning(Span::new(0, 1), "wide");
        let r = s.render_all(&[("A.kt", "é f n")], DiagnosticNames::Hidden);
        assert_eq!(r, "A.kt:1:1: warning: wide\né f n\n^\n");
    }

    #[test]
    fn decapitalizes_like_kotlincs_plain_renderer() {
        assert_eq!(
            decapitalize_if_needed("Return type mismatch."),
            "return type mismatch."
        );
        assert_eq!(decapitalize_if_needed("Kotlin home"), "Kotlin home");
        assert_eq!(decapitalize_if_needed("Java class"), "Java class");
        assert_eq!(decapitalize_if_needed("API version 2.0"), "API version 2.0");
        assert_eq!(
            decapitalize_if_needed("'-progressive' is"),
            "'-progressive' is"
        );
        assert_eq!(
            decapitalize_if_needed("already lowercase"),
            "already lowercase"
        );
        assert_eq!(decapitalize_if_needed(""), "");
        assert_eq!(
            render_message(
                Some(names::REDUNDANT_ANNOTATION),
                "Annotation",
                DiagnosticNames::Rendered
            ),
            "[REDUNDANT_ANNOTATION] Annotation"
        );
        assert_eq!(
            render_message(
                Some(names::REDUNDANT_ANNOTATION),
                "Annotation",
                DiagnosticNames::Hidden
            ),
            "annotation"
        );
        assert_eq!(
            render_message(None, "Unnamed", DiagnosticNames::Rendered),
            "unnamed"
        );
    }

    #[test]
    fn a_source_sink_reports_under_its_file_and_is_absorbed_in_order() {
        let mut module = DiagSink::new();
        module.warning(Span::new(1, 2), "before");
        let mut source = module.for_source(3);
        assert!(!source.has_errors());
        source.error(Span::new(4, 5), "in the file");
        source.module_warning(names::REDUNDANT_ANNOTATION, "configuration");
        source.module_error("clash");
        assert_eq!(module.diags.len(), 1);

        module.absorb(&mut source);

        let reported = module
            .diags
            .iter()
            .map(|diagnostic| (diagnostic.file, diagnostic.msg.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(reported, [(0, "before"), (3, "in the file")]);
        assert_eq!(module.module_diagnostics.len(), 1);
        assert_eq!(module.module_errors, ["clash"]);
        assert!(source.diags.is_empty() && source.module_errors.is_empty());
    }

    #[test]
    fn a_source_sink_knows_the_module_already_failed() {
        let mut module = DiagSink::new();
        let mut first = module.for_source(0);
        first.error(Span::new(0, 1), "broken");
        module.absorb(&mut first);
        assert!(first.has_errors(), "its own error now lives in the module");
        assert_eq!(first.error_count(), 0);

        let second = module.for_source(1);
        assert!(second.has_errors());
        assert!(second.diags.is_empty());
    }

    #[test]
    fn absorbing_keeps_one_copy_of_a_module_warning() {
        let mut module = DiagSink::new();
        module.module_warning(names::REDUNDANT_ANNOTATION, "configuration");
        let mut source = module.for_source(1);
        source.module_warning(names::REDUNDANT_ANNOTATION, "configuration");
        module.absorb(&mut source);
        assert_eq!(module.module_diagnostics.len(), 1);
    }
}
