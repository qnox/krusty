//! A class's constructors, as written.
//!
//! A secondary constructor is the one declaration that is neither a function nor a property: it
//! carries its own parameters, its own delegation, and its own source lines, and every later phase
//! that needs one of those reads it from here.

use super::{AnnotationRef, ClassDecl, ExprId, Param, Span};
use crate::types::Visibility;

/// A secondary constructor `constructor(params) [: this(args) | : super(args)] [{ body }]`.
#[derive(Clone, Debug)]
pub struct SecondaryCtor {
    pub annotations: Vec<AnnotationRef>,
    pub annotation_args: Vec<Vec<ExprId>>,
    pub params: Vec<Param>,
    pub delegation: CtorDelegation,
    pub body: Option<ExprId>,
    /// Source range from `constructor` through its delegation call or body.
    pub span: Span,
    /// `true` for a secondary constructor that wrote `actual`. Like every other member, it
    /// actualizes — or fails to — independently of the classifier that declares it.
    pub is_actual: bool,
    /// Source range from the declaration's FIRST MODIFIER, or from the `constructor` keyword when
    /// it wrote none, through the same end as [`Self::span`]. A constructor has no name, so this
    /// is what a diagnostic about the declaration itself points at; [`Self::span`] deliberately
    /// starts at the keyword and cannot stand in for it.
    pub declaration_span: Span,
    /// Source range from the `constructor` keyword through the parameter list's `)`: the
    /// constructor's signature, which a conflict diagnostic points at.
    pub signature_span: Span,
    /// 1-based source line of the `constructor` keyword. The parser leaves this 0 and the same
    /// post-pass that fills `ClassDecl::decl_line` rewrites it; 0 = unknown (no debug table).
    pub decl_line: u32,
    /// Source line of the written `this` or `super`, or of the signature's closing `)` when
    /// delegation is implicit. Before the debug-line pass this stores the written keyword's
    /// offset, or zero when absent.
    pub delegation_line: u32,
    /// The written `this` or `super` keyword. Empty when the constructor delegates implicitly.
    /// Delegation diagnostics point here; the line above is only the debug-info anchor.
    pub delegation_keyword: Span,
    /// The written delegation, from `this` or `super` through its `)`. An implicit delegation is
    /// empty, at the end of the parameter list.
    pub delegation_span: Span,
    /// Each delegation argument's `name =` label, parallel to the arguments; empty when none is
    /// named. Delegation diagnostics about a named argument point here.
    pub delegation_argument_name_spans: Vec<Option<Span>>,
    /// 1-based source line this constructor's declaration ENDS on — its delegation's closing `)`
    /// or its block's `}`. Filled by the same post-pass.
    pub decl_end_line: u32,
    /// The visibility the declaration was written with. A secondary constructor is the one member
    /// whose modifiers used to be dropped, which published every `private constructor` publicly.
    pub visibility: Visibility,
    /// Whether a visibility modifier was written: an unmodified constructor is `Public` in
    /// [`Self::visibility`], yet `private` in an enum class.
    pub visibility_written: bool,
}

/// Modifiers written on a class's primary constructor header (`actual private constructor(...)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryConstructorModifiers {
    /// The PRIMARY constructor's declared visibility (`class C protected constructor(…)`) —
    /// `Public` when unmodified. Carried into `@Metadata` `Constructor.flags`; a protected one
    /// also reaches the JVM `<init>` access flags.
    pub visibility: Visibility,
    /// Span of an explicit primary-constructor visibility modifier. The data-copy visibility
    /// migration diagnostic points at the modifier rather than the whole constructor.
    pub visibility_span: Option<Span>,
    /// Whether the primary constructor wrote `actual` (`actual class C actual constructor()`).
    /// Like every other member it actualizes, or fails to, independently of its class.
    pub is_actual: bool,
}

impl Default for PrimaryConstructorModifiers {
    fn default() -> Self {
        Self {
            visibility: Visibility::Public,
            visibility_span: None,
            is_actual: false,
        }
    }
}

/// The source lines a class's PRIMARY constructor declaration owns. The parser stores each token's
/// OFFSET and the post-pass that fills `ClassDecl::decl_line` rewrites it to its 1-based line, like
/// [`SecondaryCtor::delegation_line`]; 0 = not written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrimaryCtorLines {
    /// The written constructor header's first modifier, annotation, `constructor` keyword, or `(`.
    /// Retained as the legacy header anchor for declarations whose own start is not recorded.
    pub open_line: u32,
    /// Where the constructor itself starts: its `constructor` keyword, or its parameter list's `(`
    /// when it wrote none. Annotations and modifiers in front of the keyword do not move it — the
    /// same start [`SecondaryCtor::decl_line`] records. kotlinc maps an ordinary constructor's
    /// trailing `return` and a JVM value class's whole rebuilt private `<init>` here.
    pub decl_line: u32,
    /// The parameter list's closing `)`. kotlinc maps the `$default` overload's `return` here.
    pub close_line: u32,
    /// The supertype delegation's own line (`base_class_span`), where kotlinc maps an inner
    /// class's implicit outer receiver passed to an inner superclass constructor.
    pub super_call_line: u32,
}

impl PrimaryCtorLines {
    /// Construct from parser offsets before debug line mapping fills `super_call_line`.
    pub fn parsed(open_line: u32, decl_line: u32, close_line: u32) -> Self {
        Self {
            open_line,
            decl_line,
            close_line,
            super_call_line: 0,
        }
    }
}

/// How a secondary constructor delegates: to another constructor of the same class (`this(...)`),
/// to a base-class constructor (`super(...)`), or implicitly (none written).
#[derive(Clone, Debug)]
pub enum CtorDelegation {
    None,
    This(CtorDelegationCall),
    Super(CtorDelegationCall),
}

#[derive(Clone, Debug)]
pub struct CtorDelegationCall {
    pub args: Vec<ExprId>,
    pub names: Vec<Option<String>>,
    /// Source span of each named argument's label, parallel to [`Self::names`]. A positional
    /// argument and a call that was not written in source have `None`.
    pub name_spans: Vec<Option<Span>>,
    /// Whether the last argument was written as a SYNTACTIC trailing lambda (`f(1) {}`). A `this(…)` /
    /// `super(…)` delegation can never have one; a constructor CALL can, and the distinction decides
    /// whether that argument may fill a `vararg` slot.
    pub trailing_lambda: bool,
}

impl CtorDelegationCall {
    /// A constructor call whose named arguments have no source label spans.
    pub(crate) fn new(
        args: Vec<ExprId>,
        names: Vec<Option<String>>,
        trailing_lambda: bool,
    ) -> Self {
        Self {
            args,
            names,
            name_spans: Vec::new(),
            trailing_lambda,
        }
    }
}

/// A class with NO primary constructor names its base class WITHOUT parentheses — `class D : Base {
/// constructor(): super(…) }` — because the base arguments come from each secondary `super(…)`. The
/// parser parks every parenless supertype in `supertypes` and promotes only the ones naming a class
/// declared in the SAME FILE (`fixup_parenless_base_classes`); it cannot see another source file or
/// a classpath, where a base class and an interface look identical. Semantic callers pass one
/// origin-neutral `is_base_class` query and get back the supertype that is really the base.
pub fn parenless_base_supertype(
    class: &ClassDecl,
    mut is_base_class: impl FnMut(&str) -> bool,
) -> Option<&str> {
    if class.primary_ctor_annotations.is_some() || class.base_class.is_some() {
        return None;
    }
    let delegates_to_super = class.secondary_ctors.iter().any(|constructor| {
        matches!(
            constructor.delegation,
            CtorDelegation::Super(_) | CtorDelegation::None
        )
    });
    if !delegates_to_super {
        return None;
    }
    class
        .supertypes
        .iter()
        .map(|supertype| supertype.name.as_str())
        .find(|name| is_base_class(name))
}
