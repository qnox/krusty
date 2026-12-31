//! The reporter every declaration checker reports through.
//!
//! A check is a function over a subject that reports through a [`Reporter`]. The reporter
//! accepts a kotlinc [`DiagnosticName`], takes the severity from the release's diagnostic table,
//! and owns suppression, so a check cannot report a mis-severed diagnostic or bypass `@Suppress`.
//! The frontend registers its checks over resolved declarations in `resolve::checkers`; a backend
//! registers the checks that need its own facts (the JVM's physical signatures) in a table over
//! its own subject type and runs them through the same reporter. Neither side learns the
//! other's facts.

use crate::ast::ModifierKeyword;
use crate::diag::names::DiagnosticSeverity;
use crate::diag::{DiagSink, DiagnosticName, Span};
use crate::kotlin_version::ReferenceProfile;
use crate::lexical_policy::LexicalPolicy;
use crate::types::TypeName;

/// The source ranges of one declaration that a [`Position`] selects among.
pub struct SourceSpans {
    /// The range kotlinc reports on when no more specific position applies.
    pub default: Span,
    pub modifiers: Vec<(ModifierKeyword, Span)>,
    /// Each annotation application, by its resolved identity.
    pub annotations: Vec<(TypeName, Span)>,
    /// The identifier that names the declaration, when the declaration has one.
    pub name: Option<Span>,
}

/// kotlinc's general positioning strategies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// The whole range the subject's spans default to.
    Whole,
    /// The written modifier keyword.
    Modifier(ModifierKeyword),
    /// The application of the annotation with this resolved identity.
    Annotation(TypeName),
    /// This exact range, for a check that already holds the position kotlinc reports on. The
    /// JVM clash checks use it: the representation passes locate each clashing declaration
    /// (its signature, or the class name for a signature no declaration owns) as one offset.
    Exact(Span),
    /// The identifier that names the declaration.
    DeclarationName,
}

impl SourceSpans {
    /// A declaration known only by one range.
    pub fn at(span: Span) -> Self {
        Self {
            default: span,
            modifiers: Vec::new(),
            annotations: Vec::new(),
            name: None,
        }
    }

    pub fn locate(&self, position: Position) -> Span {
        let found = match position {
            Position::Whole => Some(self.default),
            Position::Modifier(keyword) => self
                .modifiers
                .iter()
                .find_map(|(written, span)| (*written == keyword).then_some(*span)),
            Position::Annotation(identity) => self
                .annotations
                .iter()
                .find_map(|(applied, span)| (*applied == identity).then_some(*span)),
            Position::Exact(span) => Some(span),
            Position::DeclarationName => self.name,
        };
        found.unwrap_or(self.default)
    }
}

/// The only way a checker reports.
pub struct Reporter<'d> {
    diags: &'d mut DiagSink,
    reference: ReferenceProfile,
    /// The lexical policies in force at the declaration.
    policies: &'d [LexicalPolicy],
}

impl<'d> Reporter<'d> {
    pub fn new(
        diags: &'d mut DiagSink,
        reference: ReferenceProfile,
        policies: &'d [LexicalPolicy],
    ) -> Self {
        Self {
            diags,
            reference,
            policies,
        }
    }

    /// The release the diagnostics are reported for.
    pub fn reference(&self) -> ReferenceProfile {
        self.reference
    }

    /// Report `name` at `at` within `spans`. `message` is kotlinc's `renderMessage()`. A warning
    /// is dropped when an enclosing `@Suppress` names it; an error is not suppressible. A name the
    /// reference release does not declare is reported as an error.
    pub fn report(
        &mut self,
        spans: &SourceSpans,
        name: DiagnosticName,
        at: Position,
        message: impl Into<String>,
    ) {
        let span = spans.locate(at);
        match name.severity(self.reference.release()) {
            Some(DiagnosticSeverity::Warning | DiagnosticSeverity::StrongWarning) => {
                let suppressed = self.policies.iter().rev().any(|policy| {
                    matches!(policy, LexicalPolicy::Suppress(suppressed) if suppressed == name.as_str())
                });
                if !suppressed {
                    self.diags.warning_named(span, name, message);
                }
            }
            _ => self.diags.error_named(span, name, message),
        }
    }
}

/// The declaration that holds a function, as far as the host-dependent checks are concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionHost {
    NamedObject,
    Companion {
        of_interface: bool,
    },
    /// Top level, a local scope, an anonymous object, an enum entry, or an ordinary classifier.
    Elsewhere,
}

/// A resolved function declaration.
pub struct FunctionSubject {
    pub spans: SourceSpans,
    pub host: FunctionHost,
    pub is_override: bool,
    pub is_public: bool,
    pub is_suspend: bool,
}

/// A lambda literal with its final type. `spans` carries the annotations written on the lambda.
pub struct LambdaSubject {
    pub spans: SourceSpans,
    /// The lambda is a suspend function, by its modifier or by the type it is expected to have.
    pub is_suspend: bool,
}
