//! The registry of declaration checkers: one small module per kotlinc check.
//!
//! A checker is a function over a resolved subject that reports through a [`Reporter`]. The
//! subject carries resolved facts and the host's identity, built once by the `Checker`; a checker
//! therefore performs no lookup, no spelling comparison and no typing of its own. The reporter
//! accepts a kotlinc [`DiagnosticName`] and one of kotlinc's general [`Position`] strategies, takes
//! the severity from the release's diagnostic table, and owns suppression, so a checker cannot
//! report a mis-severed diagnostic or bypass `@Suppress`.
//!
//! Checks are registered per subject kind, in two sets as kotlinc has them: the common checks run
//! on every platform, and a platform's checks run only when compiling for it. Adding a check is
//! one module plus one entry in the set it belongs to.

mod jvm_static;
mod tailrec;

use crate::ast::ModifierKeyword;
use crate::compilation_target::CompilationTarget;
use crate::diag::names::DiagnosticSeverity;
use crate::diag::{DiagSink, DiagnosticName, Span};
use crate::kotlin_version::ReferenceProfile;
use crate::lexical_policy::LexicalPolicy;
use crate::types::TypeName;

/// The declaration that holds a function, as far as the host-dependent checks are concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum FunctionHost {
    NamedObject,
    Companion {
        of_interface: bool,
    },
    /// Top level, a local scope, an anonymous object, an enum entry, or an ordinary classifier.
    Elsewhere,
}

/// The source ranges of one declaration that a [`Position`] selects among.
pub(in crate::resolve) struct SourceSpans {
    /// The range kotlinc reports on when no more specific position applies.
    pub(in crate::resolve) default: Span,
    pub(in crate::resolve) modifiers: Vec<(ModifierKeyword, Span)>,
    /// Each annotation application, by its resolved identity.
    pub(in crate::resolve) annotations: Vec<(TypeName, Span)>,
}

/// kotlinc's general positioning strategies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum Position {
    /// The written modifier keyword.
    Modifier(ModifierKeyword),
    /// The application of the annotation with this resolved identity.
    Annotation(TypeName),
}

impl SourceSpans {
    fn locate(&self, position: Position) -> Span {
        let found = match position {
            Position::Modifier(keyword) => self
                .modifiers
                .iter()
                .find_map(|(written, span)| (*written == keyword).then_some(*span)),
            Position::Annotation(identity) => self
                .annotations
                .iter()
                .find_map(|(applied, span)| (*applied == identity).then_some(*span)),
        };
        found.unwrap_or(self.default)
    }
}

/// A member of a class, as the class-level checks see it.
pub(in crate::resolve) struct MemberSubject {
    pub(in crate::resolve) spans: SourceSpans,
    pub(in crate::resolve) is_tailrec: bool,
    /// Declared `open` or `abstract`.
    pub(in crate::resolve) is_open_or_abstract: bool,
}

/// A resolved class declaration.
pub(in crate::resolve) struct ClassSubject {
    /// Whether the class's members can be overridden: it is open, abstract or an interface.
    pub(in crate::resolve) members_overridable: bool,
    pub(in crate::resolve) members: Vec<MemberSubject>,
}

/// A resolved function declaration.
pub(in crate::resolve) struct FunctionSubject {
    pub(in crate::resolve) spans: SourceSpans,
    pub(in crate::resolve) host: FunctionHost,
    pub(in crate::resolve) is_override: bool,
    pub(in crate::resolve) is_public: bool,
}

/// The only way a checker reports.
pub(in crate::resolve) struct Reporter<'d> {
    diags: &'d mut DiagSink,
    reference: ReferenceProfile,
    /// The lexical policies in force at the declaration.
    policies: &'d [LexicalPolicy],
}

impl<'d> Reporter<'d> {
    pub(in crate::resolve) fn new(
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
    pub(in crate::resolve) fn reference(&self) -> ReferenceProfile {
        self.reference
    }

    /// Report `name` at `at` within `spans`. `message` is kotlinc's `renderMessage()`. A warning
    /// is dropped when an enclosing `@Suppress` names it; an error is not suppressible. A name the
    /// reference release does not declare is reported as an error.
    pub(in crate::resolve) fn report(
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

    /// Report a check whose kotlinc name is not yet recorded.
    ///
    /// Temporary: the `@JvmStatic` checks use it until their names land with kotlinc-pinned tests,
    /// and it is deleted with that change.
    pub(in crate::resolve) fn report_pending_name(
        &mut self,
        spans: &SourceSpans,
        at: Position,
        message: impl Into<String>,
    ) {
        self.diags.error(spans.locate(at), message);
    }
}

type ClassCheck = fn(&ClassSubject, &mut Reporter<'_>);
type FunctionCheck = fn(&FunctionSubject, &mut Reporter<'_>);

/// The checks one platform runs, per subject kind.
struct CheckSet {
    class: &'static [ClassCheck],
    function: &'static [FunctionCheck],
}

/// Checks every platform runs.
const COMMON_CHECKS: CheckSet = CheckSet {
    class: &[tailrec::check],
    function: &[],
};

/// Checks only a JVM compilation runs.
const JVM_CHECKS: CheckSet = CheckSet {
    class: &[],
    function: &[jvm_static::check],
};

/// The platform set for `target`, if it has one.
fn platform_checks(target: CompilationTarget) -> Option<&'static CheckSet> {
    match target {
        CompilationTarget::Jvm => Some(&JVM_CHECKS),
        _ => None,
    }
}

/// Run every class check that applies to `target`.
pub(in crate::resolve) fn check_class(
    target: CompilationTarget,
    subject: &ClassSubject,
    reporter: &mut Reporter<'_>,
) {
    for check in COMMON_CHECKS.class.iter().chain(
        platform_checks(target)
            .into_iter()
            .flat_map(|set| set.class),
    ) {
        check(subject, reporter);
    }
}

/// Run every function check that applies to `target`.
pub(in crate::resolve) fn check_function(
    target: CompilationTarget,
    subject: &FunctionSubject,
    reporter: &mut Reporter<'_>,
) {
    for check in COMMON_CHECKS.function.iter().chain(
        platform_checks(target)
            .into_iter()
            .flat_map(|set| set.function),
    ) {
        check(subject, reporter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlin_version::KotlinVersion;
    use crate::types::type_name;

    fn reference() -> ReferenceProfile {
        ReferenceProfile::of_release(KotlinVersion::V2_5_0)
    }

    fn jvm_static_function(host: FunctionHost) -> FunctionSubject {
        FunctionSubject {
            spans: SourceSpans {
                default: Span::new(10, 30),
                modifiers: Vec::new(),
                annotations: vec![(type_name("kotlin/jvm/JvmStatic"), Span::new(2, 12))],
            },
            host,
            is_override: false,
            is_public: true,
        }
    }

    fn run_function(target: CompilationTarget, subject: &FunctionSubject) -> Vec<String> {
        let mut diags = DiagSink::new();
        let mut reporter = Reporter::new(&mut diags, reference(), &[]);
        check_function(target, subject, &mut reporter);
        diags
            .diags
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}..{} {}",
                    diagnostic.span.lo, diagnostic.span.hi, diagnostic.msg
                )
            })
            .collect()
    }

    #[test]
    fn a_jvm_static_check_runs_on_the_jvm_only() {
        let subject = jvm_static_function(FunctionHost::Elsewhere);
        let message = "2..12 only members in named objects and companion objects can be annotated \
                       with '@JvmStatic'.";
        assert_eq!(run_function(CompilationTarget::Jvm, &subject), [message]);
        assert!(run_function(CompilationTarget::Native, &subject).is_empty());
        assert!(run_function(CompilationTarget::WasmJs, &subject).is_empty());
    }

    #[test]
    fn a_function_a_host_can_make_static_is_accepted() {
        for host in [
            FunctionHost::NamedObject,
            FunctionHost::Companion {
                of_interface: false,
            },
            FunctionHost::Companion { of_interface: true },
        ] {
            assert!(run_function(CompilationTarget::Jvm, &jvm_static_function(host)).is_empty());
        }
    }

    #[test]
    fn a_position_falls_back_to_the_declaration_default() {
        let spans = SourceSpans {
            default: Span::new(1, 9),
            modifiers: vec![(ModifierKeyword::Tailrec, Span::new(2, 3))],
            annotations: Vec::new(),
        };
        assert_eq!(
            spans.locate(Position::Modifier(ModifierKeyword::Tailrec)),
            Span::new(2, 3)
        );
        assert_eq!(
            spans.locate(Position::Modifier(ModifierKeyword::Open)),
            Span::new(1, 9)
        );
    }
}
