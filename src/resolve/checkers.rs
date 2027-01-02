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

mod collection_literal;
mod redeclaration;
mod tailrec;

pub(in crate::resolve) use crate::checker_registry::{
    FunctionHost, FunctionSubject, LambdaSubject, Position, Reporter, SourceSpans,
};
use crate::compilation_target::CompilationTarget;

/// What a declaration can conflict with: declarations of different spaces never do, even when they
/// share a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::resolve) enum ConflictSpace {
    /// The local variables one scope declares.
    LocalVariables,
    /// The value parameters of one parameter list.
    ValueParameters,
    /// The type parameters of one declaration.
    TypeParameters,
    /// The entries of one enum class.
    EnumEntries,
    /// The properties one class declares, those its primary constructor declares included.
    MemberProperties,
}

/// One declaration of a conflicting group.
pub(in crate::resolve) struct GroupedDeclaration {
    /// The identifier that names the declaration.
    pub(in crate::resolve) name: crate::diag::Span,
    /// kotlinc's rendering of the declaration.
    pub(in crate::resolve) display: String,
}

/// Declarations of one scope that share a name and a [`ConflictSpace`], in source order. A group
/// always holds at least two.
pub(in crate::resolve) struct ConflictGroup {
    pub(in crate::resolve) declarations: Vec<GroupedDeclaration>,
    pub(in crate::resolve) listing: GroupListing,
}

/// What a member's message lists of its group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum GroupListing {
    /// Every member, the one reported included.
    EveryMember,
    /// The other members of the group only.
    OtherMembers,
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

/// What a typed expression is, as far as the expression checks go.
pub(in crate::resolve) enum ExpressionKind {
    /// A `[…]` written outside an annotation. `feature_unsupported` is the `UNSUPPORTED_FEATURE`
    /// message of the `CollectionLiterals` feature when the file does not enable it.
    CollectionLiteral { feature_unsupported: Option<String> },
}

/// A typed expression. The `Checker` builds it once the expression is finalized, so a check reads
/// resolved facts only.
pub(in crate::resolve) struct ExpressionSubject {
    pub(in crate::resolve) spans: SourceSpans,
    pub(in crate::resolve) kind: ExpressionKind,
}

type ClassCheck = fn(&ClassSubject, &mut Reporter<'_>);
type FunctionCheck = fn(&FunctionSubject, &mut Reporter<'_>);
type ExpressionCheck = fn(&ExpressionSubject, &mut Reporter<'_>);
type LambdaCheck = fn(&LambdaSubject, &mut Reporter<'_>);
type GroupCheck = fn(&ConflictGroup, &mut Reporter<'_>);

/// The checks one platform runs, per subject kind.
struct CheckSet {
    class: &'static [ClassCheck],
    function: &'static [FunctionCheck],
    expression: &'static [ExpressionCheck],
    lambda: &'static [LambdaCheck],
    group: &'static [GroupCheck],
}

/// Checks every platform runs.
const COMMON_CHECKS: CheckSet = CheckSet {
    class: &[tailrec::check],
    function: &[],
    expression: &[collection_literal::check],
    lambda: &[],
    group: &[redeclaration::check],
};

/// Checks only a JVM compilation runs.
const JVM_CHECKS: CheckSet = CheckSet {
    class: &[],
    function: crate::jvm::declaration_checks::FUNCTION_CHECKS,
    expression: &[],
    lambda: crate::jvm::declaration_checks::LAMBDA_CHECKS,
    group: &[],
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

/// Run every expression check that applies to `target`.
pub(in crate::resolve) fn check_expression(
    target: CompilationTarget,
    subject: &ExpressionSubject,
    reporter: &mut Reporter<'_>,
) {
    for check in COMMON_CHECKS.expression.iter().chain(
        platform_checks(target)
            .into_iter()
            .flat_map(|set| set.expression),
    ) {
        check(subject, reporter);
    }
}

/// Run every lambda check that applies to `target`.
pub(in crate::resolve) fn check_lambda(
    target: CompilationTarget,
    subject: &LambdaSubject,
    reporter: &mut Reporter<'_>,
) {
    for check in COMMON_CHECKS.lambda.iter().chain(
        platform_checks(target)
            .into_iter()
            .flat_map(|set| set.lambda),
    ) {
        check(subject, reporter);
    }
}

/// Run every conflict-group check that applies to `target`.
pub(in crate::resolve) fn check_conflict_group(
    target: CompilationTarget,
    subject: &ConflictGroup,
    reporter: &mut Reporter<'_>,
) {
    for check in COMMON_CHECKS.group.iter().chain(
        platform_checks(target)
            .into_iter()
            .flat_map(|set| set.group),
    ) {
        check(subject, reporter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::ModifierKeyword;
    use crate::diag::{DiagSink, DiagnosticName, Span};
    use crate::kotlin_version::{KotlinVersion, ReferenceProfile};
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
                name: None,
            },
            host,
            is_override: false,
            is_public: true,
            is_suspend: false,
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

    fn collection_literal(feature_unsupported: Option<&str>) -> ExpressionSubject {
        ExpressionSubject {
            spans: SourceSpans::at(Span::new(4, 9)),
            kind: ExpressionKind::CollectionLiteral {
                feature_unsupported: feature_unsupported.map(str::to_string),
            },
        }
    }

    fn run_expression(subject: &ExpressionSubject) -> Vec<String> {
        let mut diags = DiagSink::new();
        let mut reporter = Reporter::new(&mut diags, reference(), &[]);
        check_expression(CompilationTarget::Jvm, subject, &mut reporter);
        diags
            .diags
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}..{} {} {}",
                    diagnostic.span.lo,
                    diagnostic.span.hi,
                    diagnostic.name.map_or("<unnamed>", DiagnosticName::as_str),
                    diagnostic.msg
                )
            })
            .collect()
    }

    #[test]
    fn a_collection_literal_with_the_feature_off_reports_both_names_on_the_literal() {
        assert_eq!(
            run_expression(&collection_literal(Some("feature off"))),
            [
                "4..9 UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR Array literals outside of annotations are unsupported.",
                "4..9 UNSUPPORTED_FEATURE feature off",
            ]
        );
    }

    #[test]
    fn a_collection_literal_with_the_feature_on_reports_nothing() {
        assert!(run_expression(&collection_literal(None)).is_empty());
    }

    #[test]
    fn a_jvm_static_check_runs_on_the_jvm_only() {
        let subject = jvm_static_function(FunctionHost::Elsewhere);
        let message = "2..12 Only members in named objects and companion objects can be annotated \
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
            name: None,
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
