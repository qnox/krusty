//! Index-based arena AST (data-oriented: no `Box`/`Rc` graph, all edges are `u32` ids into
//! parallel `Vec`s, so a file's whole AST is one bulk-freeable allocation block).

mod language_policy;
mod retained_defaults;
mod return_labels;
mod span_index;
mod statement_render;
mod traversal;
use crate::diag::Span;
use crate::kt_string::KtString;
use crate::types::{ContextParameterKind, Visibility};
use retained_defaults::{retain_class_default_spans, retain_param_default_spans};
pub(crate) use return_labels::ReturnLabelSpans;
use traversal::{any_class_decl_expr, any_fun_decl_expr, any_property_decl_expr};

mod backing_field_reads;
mod binary_reference_tokens;
mod call_shape;
mod classifier_owners;
mod compound_assignments;
mod constant_strings;
mod constructors;
mod declaration_prefixes;
pub(crate) mod definitely_evaluated;
mod destructuring;
mod external_modifier_targets;
mod import_path;
mod operators;
mod property_initializers;
mod property_shape;
mod type_refs;
pub use language_policy::FileLanguagePolicy;
pub use type_refs::{QualifierArgumentLists, QualifierSegmentArguments, TrFlags, TypeRef};
mod use_site_annotations;
mod value_class_syntax;
pub use backing_field_reads::{accessor_uses_backing_field, getter_declares_field};
pub use binary_reference_tokens::BinaryReferenceTokens;
pub(crate) use call_shape::explicit_call_receiver;
pub use call_shape::{first_lambda_param_or_it, lambda_params_or_implicit};
pub use constructors::{CtorDelegation, CtorDelegationCall, PrimaryCtorLines, SecondaryCtor};
pub use declaration_prefixes::{
    DeclarationPrefix, DeclarationPrefixes, ModifierKeyword, WrittenModifiers,
};
pub use destructuring::{DestructureProperty, DestructuringSyntax};
pub use external_modifier_targets::{ExternalModifierTarget, ExternalModifierUse};
pub use import_path::ImportPath;
use operators::{binop, unop};
pub use operators::{BinOp, UnOp};
pub(crate) use property_shape::setter_param_or_value;
pub use property_shape::{
    has_backing_field, has_instance_backing_field, is_computed_companion_prop,
    is_computed_member_prop,
};
pub use use_site_annotations::UseSiteAnnotation;
pub use value_class_syntax::ValueClassKeyword;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct ExprId(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct StmtId(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct DeclId(pub u32);

#[derive(Clone, Debug)]
pub enum Expr {
    IntLit(i64),
    LongLit(i64),
    /// Unsigned integer literals (`1u`, `0xFFu`, `1uL`). The value is the unsigned magnitude; the
    /// backend reinterprets it as the signed `int`/`long` bit pattern it is represented by.
    UIntLit(i64),
    ULongLit(i64),
    DoubleLit(f64),
    FloatLit(f32),
    BoolLit(bool),
    /// A `String` literal, held as its UTF-16 code UNITS (see [`KtString`]). Not a Rust `String`:
    /// `"\uD800"` and `"\uD83D\uDE00"` denote surrogate code units, which no `String` can hold.
    StringLit(KtString),
    /// A `Char` literal, held as its UTF-16 code UNIT (see `IrConst::Char`). Not a Rust `char`: a
    /// lone surrogate (`'\uD800'`) is a legal Kotlin `Char` but not a legal Unicode scalar value.
    CharLit(u16),
    NullLit,
    /// Annotation-only array literal (`[a, b]`). Its declared array type comes from the selected
    /// annotation element, so the parser retains the element expressions without choosing an
    /// `arrayOf`/primitive-array factory.
    AnnotationArrayLiteral(Vec<ExprId>),
    /// Valid annotation-value syntax that the annotation checker cannot model yet. Keeping the
    /// source form as an explicit AST fact lets the annotation-consumption site issue the error;
    /// inert annotation positions are never consumed, and no fabricated name enters resolution.
    UnsupportedAnnotationArgument(UnsupportedAnnotationArgument),
    Name(String),
    /// `operand!!` — not-null assertion (throws NPE if null, else the value).
    NotNull {
        operand: ExprId,
    },
    /// `lhs ?: rhs` — Elvis (lhs if non-null, else rhs).
    Elvis {
        lhs: ExprId,
        rhs: ExprId,
    },
    /// A string template `"a${e}b$c"` — alternating literal and interpolated-expression parts.
    Template(Vec<TemplatePart>),
    /// `receiver?.name` (args `None`) or `receiver?.name(args)` — a safe call: evaluates to `null`
    /// when the receiver is null, else the member access / call result.
    SafeCall {
        receiver: ExprId,
        name: String,
        args: Option<Vec<ExprId>>,
    },
    /// `throw operand` — raises an exception; an expression of bottom type `Nothing`.
    Throw {
        operand: ExprId,
    },
    /// `return value` / `return@label value` used in expression position (`x ?: return null`). An
    /// expression of bottom type `Nothing` — it transfers control out of the enclosing function.
    Return {
        value: Option<ExprId>,
        label: Option<String>,
    },
    /// `break` / `break@label` used in EXPRESSION position (`val v = m[k] ?: break`). An expression of
    /// bottom type `Nothing` — it transfers control out of the enclosing (labelled) loop. (A statement-
    /// position `break` is `Stmt::Break`.)
    Break {
        label: Option<String>,
    },
    /// `continue` / `continue@label` used in EXPRESSION position (`m[k] ?: continue`). Bottom type
    /// `Nothing` — it jumps to the next iteration of the enclosing (labelled) loop.
    Continue {
        label: Option<String>,
    },
    /// A lambda literal `{ param -> body }` / `{ body }` (implicit `it`). krusty only supports it as
    /// the trailing argument of an *inlined* scope function (`let`/`also`); `body` is a `Block`.
    Lambda {
        params: Vec<String>,
        body: ExprId,
    },
    /// `try { body } catch (e: T) { … } … [finally { … }]` — the value is the body's, or a matching
    /// catch's; `finally` runs on every exit (for effect). Each `body`/handler/finally is a `Block`.
    Try {
        body: ExprId,
        catches: Vec<CatchClause>,
        finally: Option<ExprId>,
    },
    /// `operand is T` / `operand !is T` — a type test (`instanceof`), evaluates to `Boolean`.
    Is {
        operand: ExprId,
        ty: TypeRef,
        negated: bool,
    },
    /// `operand as T` / `operand as? T` — a cast (`checkcast`). `nullable` ⇒ `as?` (instanceof,
    /// `null` on mismatch). Result type is `T`.
    As {
        operand: ExprId,
        ty: TypeRef,
        nullable: bool,
    },
    /// `value in start..end` / `value !in start..end` — range membership, evaluates to `Boolean`.
    /// `kind` is the range form (`..`/`until`/`downTo`); `negated` ⇒ `!in`. (Range membership only;
    /// a non-range container would resolve `contains`, not yet modeled.)
    InRange {
        value: ExprId,
        start: ExprId,
        end: ExprId,
        kind: RangeKind,
        negated: bool,
    },
    /// `lo..hi` / `lo..<hi` / `lo until hi` / `lo downTo hi` as a *value* — constructs a range
    /// (`IntRange`/`LongRange`) or progression (`IntProgression` for `downTo`). Distinct from the
    /// `for`/`in` forms, which lower to counted loops / membership without materializing the object.
    RangeTo {
        lo: ExprId,
        hi: ExprId,
        kind: RangeKind,
    },
    /// `target++` / `target--` / `++target` / `--target` in *expression* (value) position — yields the
    /// old value (postfix) or new value (prefix) while updating the lvalue. Statement position keeps
    /// `Stmt::IncDec` / the member-index desugar (value discarded). `target` is currently a `Name`.
    IncDec {
        target: ExprId,
        dec: bool,
        prefix: bool,
    },
    Unary {
        op: UnOp,
        operand: ExprId,
    },
    Binary {
        op: BinOp,
        lhs: ExprId,
        rhs: ExprId,
        /// Source span of the operator token.
        operator_span: Span,
    },
    /// `receiver.name` (no call). For a bare name use `Name`.
    Member {
        receiver: ExprId,
        name: String,
    },
    /// `receiver.(callable)` — binds `receiver` as the extension receiver of a function value. A
    /// following ordinary [`Expr::Call`] supplies the callable's value arguments.
    ExtensionAccess {
        receiver: ExprId,
        callable: ExprId,
    },
    /// `array[i]` / `receiver[i, j, …]` — a subscript. A SINGLE index is an array element access or a
    /// unary `get` operator; TWO OR MORE is always a `get(i, j, …)` operator (there is no built-in
    /// multi-dimensional array in Kotlin). `indices` always has at least one element.
    Index {
        array: ExprId,
        indices: Vec<ExprId>,
    },
    /// `receiver?.name[indices]` with no parentheses around the safe call or the index. The index is
    /// part of the safe selector: `get` runs on the non-null member, and the value is null when
    /// `receiver` is null. `access` is that member; `element` is the index read on `access`.
    /// Parentheses end the selector and leave an ordinary [`Expr::Index`] of the safe call.
    SafeIndex {
        receiver: ExprId,
        access: ExprId,
        element: ExprId,
        indices: Vec<ExprId>,
    },
    /// `++receiver?.name[indices]` / `receiver?.name[indices]++`. The read, update, and write share
    /// one null check. `updated` carries the operator result's type for `set`; lowering substitutes
    /// the computed value and never evaluates that node.
    SafeIndexIncDec {
        receiver: ExprId,
        access: ExprId,
        element: ExprId,
        indices: Vec<ExprId>,
        updated: ExprId,
        dec: bool,
        prefix: bool,
    },
    /// `callee(args)`. `callee` is `Name` (free function) or `Member` (method).
    Call {
        callee: ExprId,
        args: Vec<ExprId>,
    },
    If {
        cond: ExprId,
        then_branch: ExprId,
        else_branch: Option<ExprId>,
    },
    /// `{ stmts; trailing? }` — block as an expression; trailing expr is its value.
    Block {
        stmts: Vec<StmtId>,
        trailing: Option<ExprId>,
    },
    /// `when (subject?) { conditions -> body ; else -> body }`. An arm with empty `conditions` is
    /// the `else`. With a subject, each condition is a value matched by `==`; without, each is a
    /// boolean expression.
    When {
        subject: Option<ExprId>,
        arms: Vec<WhenArm>,
    },
    /// `receiver::name` or `::name` (top-level) — a callable reference or class literal.
    /// krusty parses these to avoid cascade errors but does not implement them at runtime.
    CallableRef {
        receiver: Option<ExprId>,
        name: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedAnnotationArgument {
    NestedAnnotation,
}

#[derive(Clone, Debug)]
pub struct CatchClause {
    pub name: String,
    /// `catch (_: E)`: the parameter declares no name.
    pub unused: bool,
    pub ty: TypeRef,
    pub body: ExprId,
    /// The full catch parameter (`name: ty`) span used by parameter diagnostics.
    pub param_span: Span,
    /// The `catch` keyword's span, where the clause begins.
    pub keyword_span: Span,
    /// The 1-based line of the `catch` keyword, attached after parsing; 0 when unknown.
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct WhenArm {
    /// Empty ⇒ the `else` arm.
    pub conditions: Vec<WhenCondition>,
    /// Optional `if` condition evaluated after a subject condition matches and within the
    /// smart-cast scope established by that condition.
    pub guard: Option<ExprId>,
    pub body: ExprId,
}

/// The source-level role of a `when` branch condition.
///
/// Keeping this distinction in the transient AST prevents a subject predicate such as `in bag`
/// from being confused with a Boolean value that should be compared to the subject. Resolution
/// still checks the contained expression through the ordinary operator/call path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WhenCondition {
    SubjectEquals(ExprId),
    Predicate(ExprId),
}

impl WhenCondition {
    pub fn expression(self) -> ExprId {
        match self {
            Self::SubjectEquals(expression) | Self::Predicate(expression) => expression,
        }
    }

    pub fn is_predicate(self) -> bool {
        matches!(self, Self::Predicate(_))
    }
}

#[derive(Clone, Debug)]
pub enum TemplatePart {
    Str(KtString),
    Expr(ExprId),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// `val`/`var name (: type)? = init`
    Local {
        is_var: bool,
        name: String,
        ty: Option<TypeRef>,
        init: ExprId,
    },
    /// `lateinit var name: type` — a mutable local with no initializer (the slot defaults to `null`); a
    /// read while still null throws `UninitializedPropertyAccessException`. Kept distinct from `Local`
    /// (whose initializer is mandatory).
    LocalLateinit {
        name: String,
        ty: TypeRef,
    },
    /// `val`/`var name (: type)? by delegate` — a local delegated property. Reads route through the
    /// delegate's `getValue`; a `var`'s writes through `setValue`. No backing local of its own (only the
    /// synthesized `$delegate` local holds the delegate instance).
    LocalDelegate {
        is_var: bool,
        name: String,
        ty: Option<TypeRef>,
        delegate: ExprId,
        /// Span of the `by` keyword. A diagnostic about the delegate's suitability AS a delegate is
        /// anchored here, which is where kotlinc puts it. It travels with the statement so a body
        /// reached through another file (an inline splice) keeps its own anchor.
        by_span: Span,
    },
    /// `val (a, b, …) = init` — destructuring; each entry binds `init.componentN()`.
    /// An entry named `_` is skipped (no binding, no `componentN` call), per Kotlin.
    Destructure {
        entries: Vec<DestructureEntry>,
        init: ExprId,
    },
    /// `name = value`
    Assign {
        name: String,
        value: ExprId,
    },
    /// `name++` / `name--` / `++name` / `--name` in statement position — the increment/decrement
    /// operator on a simple variable. Kept as a real node (not desugared) because `inc`/`dec` are
    /// overloadable operators; the checker resolves built-in numeric inc/dec vs a user operator.
    IncDec {
        name: String,
        dec: bool,
        /// `++name` (true) vs `name++` (false). Semantically irrelevant in statement position, but
        /// kotlinc's bytecode shape differs (a postfix spills the old value to a temp; a prefix
        /// re-reads and pops), so it's kept for byte parity.
        prefix: bool,
    },
    /// `receiver.name = value` / `receiver?.name = value` — write a mutable property via its setter.
    AssignMember {
        receiver: ExprId,
        name: String,
        value: ExprId,
        safe: bool,
    },
    /// `array[i] = value` / `receiver[i, j, …] = value` — a subscript store (an array element store for
    /// a single index, else the `set(i, j, …, value)` operator). `indices` always has at least one.
    AssignIndex {
        array: ExprId,
        indices: Vec<ExprId>,
        value: ExprId,
    },
    /// `receiver?.name[indices] = value` and `receiver?.name[indices] op= value`. The read and write
    /// stay inside the safe selector. `access` / `element` are the non-null member and its index read.
    AssignSafeIndex {
        receiver: ExprId,
        access: ExprId,
        element: ExprId,
        indices: Vec<ExprId>,
        value: ExprId,
    },
    /// `return [expr]` (no label → returns from the enclosing function) or `return@label [expr]`
    /// (`Some(label)` → a *local* return from the lambda carrying that label — the common
    /// `forEach { return@forEach }` form; for an inline-spliced lambda the label is the inline fn name).
    Return(Option<ExprId>, Option<String>),
    /// `break` / `continue` — loop control. `Some(label)` targets the enclosing loop carrying that
    /// `label@` (`break@outer`); `None` targets the innermost loop.
    Break(Option<String>),
    Continue(Option<String>),
    While {
        cond: ExprId,
        body: ExprId,
        label: Option<String>,
    }, // body is a Block expr
    /// `do { body } while (cond)` — post-test loop (body runs at least once).
    DoWhile {
        body: ExprId,
        cond: ExprId,
        label: Option<String>,
    },
    /// `for (name in start <op> end (step s)?) body` over an integer range.
    For {
        name: String,
        range: ForRange,
        body: ExprId,
        label: Option<String>,
    },
    /// `for (name in iterable) body` over an array (element iteration).
    ForEach {
        name: String,
        iterable: ExprId,
        body: ExprId,
        label: Option<String>,
    },
    Expr(ExprId),
    /// A local function declaration: `fun name(params): Ret { body }` inside a function body.
    /// Emitted as a private static method on the file/class with a mangled name.
    LocalFun(FunDecl),
    /// A local class/object/interface declared inside a function body. Hoisted (signature collection
    /// walks fn bodies) to a top-level-equivalent class with a mangled internal name, so the checker
    /// and lowering treat it like any other class. A capturing local class fails to resolve its outer
    /// references (it's checked with no enclosing scope) → the file skips, never miscompiles.
    LocalClass(ClassDecl),
    /// A local `typealias Name<T…> = Target` declaration.
    LocalTypeAlias(TypeAliasDecl),
    /// A compound assignment whose target is not a writable name/member/index expression, such as
    /// `factory() += value`. Semantic checking selects `plusAssign`/`minusAssign`/… and validates
    /// whether the target form is legal; the parser retains the operator without desugaring it.
    CompoundAssign {
        target: ExprId,
        value: ExprId,
        op: BinOp,
        operator_span: Span,
    },
}

/// How one lambda parameter was written. Like [`DestructureEntry::ignored`] this is syntax, not a
/// spelling test: a bare `_` is unused, while a backtick-escaped `` `_` `` is an ordinary name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LambdaParameterRole {
    /// An ordinary parameter name.
    Named,
    /// `_`: the parameter is declared but binds no name.
    Unused,
    /// `(a, b)`: one parameter whose components the body destructures.
    Destructured,
}

/// One destructuring binding. `ignored` is syntax, not a spelling test: a positional bare `_`
/// skips that component, while backtick-escaped `` `_` `` declares an ordinary local. An explicit
/// name-based `_ = prop` is still ignored as a binding; the checker reads `prop` and discards it.
/// An implicit name-based `_` is the same syntax flag and is rejected, not read as a property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestructureEntry {
    pub name: String,
    /// Span of the written name, including a bare `_`.
    pub name_span: Span,
    pub mutable: bool,
    pub ignored: bool,
}

#[derive(Clone, Debug)]
pub struct TypeAliasDecl {
    pub name: String,
    pub type_params: Vec<String>,
    /// The span of each upper bound written on a type parameter, which a type alias may not have.
    pub type_param_bound_spans: Vec<Span>,
    pub target: TypeRef,
    pub span: Span,
    /// Exact span of the alias's NAME, like [`FunDecl::name_span`].
    pub name_span: Span,
    /// The whole declaration, from its first annotation or modifier through its target.
    pub declaration_span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RangeKind {
    Through, // a..b (inclusive)
    OpenEnd, // a..<b (exclusive operator)
    Until,   // a until b (exclusive infix function)
    DownTo,  // a downTo b (descending, inclusive)
}

impl RangeKind {
    /// Declaration name this syntax selects. Presentation (`..`, `..<`) is a separate spelling.
    pub(crate) fn operator_name(self) -> &'static str {
        match self {
            Self::Through => "rangeTo",
            Self::OpenEnd => "rangeUntil",
            Self::Until => "until",
            Self::DownTo => "downTo",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ForRange {
    pub start: ExprId,
    pub end: ExprId,
    pub kind: RangeKind,
    /// The `..`, `..<`, `until` or `downTo` token.
    pub operator_span: Span,
}

#[derive(Clone, Debug)]
pub struct AnnotationRef {
    /// Source spelling used only as input to name resolution.
    pub name: String,
    /// The `@` that begins this application. Target diagnostics cover the complete `@site:Name`
    /// prefix while semantic occurrence identity remains keyed by the classifier span below.
    pub at: u32,
    /// The end of the written classifier, including all qualifier segments.
    pub name_end: u32,
    /// The leading classifier token; resolved identities are keyed by this occurrence.
    pub span: Span,
    /// An explicit property use-site target retained with the semantic annotation occurrence.
    /// Other use-site targets belong to accessors/parameters and are stored by those declarations.
    pub property_site: Option<crate::types::PropertyAnnotationSite>,
}

/// Source annotations on one declaration type parameter (`<@Ann("x") T>`). The parameter and every
/// annotation retain exact spans; semantic resolution keys annotation identities by those spans.
#[derive(Clone, Debug)]
pub struct AnnotatedTypeParameter {
    pub name: String,
    pub span: Span,
    pub annotations: Vec<AnnotationRef>,
    /// Argument expressions parallel to [`Self::annotations`].
    pub annotation_args: Vec<Vec<ExprId>>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: TypeRef,
    /// The whole parameter as written: its annotations and modifiers, name, type and default. This
    /// is the range kotlinc gives the parameter's IR.
    pub span: Span,
    /// Exact role written in a `context(...)` clause. This distinguishes Kotlin 2.4 anonymous
    /// context parameters (`_: T`) from legacy unnamed context receivers (`T`); both lack a source
    /// binding but have different target debug/reflection conventions.
    pub context_kind: ContextParameterKind,
    /// `true` for a `vararg` parameter — its runtime type is `Array<ty>` and callers pack the
    /// trailing arguments into a fresh array.
    pub is_vararg: bool,
    /// Exact span of the `vararg` modifier. Present exactly when [`Self::is_vararg`] is true.
    pub vararg_span: Option<Span>,
    /// `true` when the parameter wrote `noinline`. Such an argument is MATERIALIZED — a real
    /// closure with a local of its own — where an ordinary inline function parameter is spliced at
    /// each use and owns no local. It is a MODIFIER, not a type shape: a `noinline` parameter is
    /// function-typed exactly like the spliced one beside it. `crossinline` is not this: it only
    /// forbids a non-local return, and such a parameter is still spliced.
    pub is_materialized_lambda: bool,
    /// `true` when the parameter wrote `crossinline`: still spliced, but barred from a non-local
    /// return. Only declaration metadata records it.
    pub is_crossinline: bool,
    /// Default value (`fun f(x: Int = 5)`). Filled in at the call site for omitted arguments. A
    /// default may reference parameters declared before it, matching Kotlin's left-to-right scope.
    pub default: Option<ExprId>,
    /// Simple names of annotations applied to the parameter (`@IntroducedAt("1") b: String` →
    /// `["IntroducedAt"]`). Used by the compiler-extension surface.
    pub annotations: Vec<AnnotationRef>,
    /// The argument expressions of each annotation in `annotations` (same order/length): an extension
    /// that needs an annotation's value (`@SerialName("foo")`) reads `annotation_args[i][0]`. An empty
    /// inner vec for a no-arg annotation.
    pub annotation_args: Vec<Vec<ExprId>>,
}

#[derive(Clone, Debug)]
pub enum FunBody {
    Expr(ExprId),
    Block(ExprId), // a Block expr
    None,          // (no body — not valid for v0 top-level, but parseable)
}

/// Bit-packed boolean modifiers for a [`FunDecl`]. Read through the `FunDecl` accessors of the same
/// names and build with the `with_*` chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FdFlags(u16);

impl FdFlags {
    const IS_INLINE: u16 = 1 << 0;
    const IS_FINAL: u16 = 1 << 1;
    const IS_OPEN: u16 = 1 << 2;
    const IS_OVERRIDE: u16 = 1 << 3;
    const IS_ABSTRACT: u16 = 1 << 4;
    const IS_SUSPEND: u16 = 1 << 5;
    const IS_TAILREC: u16 = 1 << 6;
    const IS_OPERATOR: u16 = 1 << 7;
    const IS_INFIX: u16 = 1 << 8;
    const IS_COMPANION_EXTENSION: u16 = 1 << 9;
    const IS_EXTERNAL: u16 = 1 << 10;
    const IS_ACTUAL: u16 = 1 << 11;
    const IS_COMPANION_BLOCK_MEMBER: u16 = 1 << 12;
    const HAS_VISIBILITY_MODIFIER: u16 = 1 << 13;

    #[inline]
    const fn with(mut self, mask: u16, on: bool) -> Self {
        if on {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
        self
    }
    #[inline]
    const fn has(self, mask: u16) -> bool {
        self.0 & mask != 0
    }

    #[inline]
    pub const fn with_is_inline(self, on: bool) -> Self {
        self.with(Self::IS_INLINE, on)
    }
    #[inline]
    pub const fn with_is_final(self, on: bool) -> Self {
        self.with(Self::IS_FINAL, on)
    }
    #[inline]
    pub const fn with_is_open(self, on: bool) -> Self {
        self.with(Self::IS_OPEN, on)
    }
    #[inline]
    pub const fn with_is_override(self, on: bool) -> Self {
        self.with(Self::IS_OVERRIDE, on)
    }
    #[inline]
    pub const fn with_is_abstract(self, on: bool) -> Self {
        self.with(Self::IS_ABSTRACT, on)
    }
    #[inline]
    pub const fn with_is_suspend(self, on: bool) -> Self {
        self.with(Self::IS_SUSPEND, on)
    }
    #[inline]
    pub const fn with_is_tailrec(self, on: bool) -> Self {
        self.with(Self::IS_TAILREC, on)
    }
    #[inline]
    pub const fn with_is_operator(self, on: bool) -> Self {
        self.with(Self::IS_OPERATOR, on)
    }
    #[inline]
    pub const fn with_is_infix(self, on: bool) -> Self {
        self.with(Self::IS_INFIX, on)
    }
    #[inline]
    pub const fn with_is_companion_extension(self, on: bool) -> Self {
        self.with(Self::IS_COMPANION_EXTENSION, on)
    }
    #[inline]
    pub const fn with_is_external(self, on: bool) -> Self {
        self.with(Self::IS_EXTERNAL, on)
    }
    #[inline]
    pub const fn with_is_actual(self, on: bool) -> Self {
        self.with(Self::IS_ACTUAL, on)
    }
    #[inline]
    pub const fn with_is_companion_block_member(self, on: bool) -> Self {
        self.with(Self::IS_COMPANION_BLOCK_MEMBER, on)
    }
    #[inline]
    pub const fn with_has_visibility_modifier(self, on: bool) -> Self {
        self.with(Self::HAS_VISIBILITY_MODIFIER, on)
    }
}

/// Where a function body ends, as 1-based source lines (0 = unknown).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FunBodyLines {
    /// A BLOCK body's closing `}` — kotlinc maps a `Unit` function's implicit `return` to this line
    /// in the `LineNumberTable`. 0 for an expression body.
    pub close: u32,
    /// The body's last line: a block's `}` or an expression body's last character — the line of
    /// the declaration's end offset, which a generated forwarder of the declaration returns on.
    pub end: u32,
}

#[derive(Clone, Debug)]
pub struct FunDecl {
    pub name: String,
    /// Extension receiver type (`fun String.foo()` → `Some("String")`). Emitted as a static
    /// method with the receiver prepended as the first parameter.
    pub receiver: Option<TypeRef>,
    pub params: Vec<Param>,
    /// Number of LEADING entries in `params` that are context parameters (`context(a: A) fun f()`).
    /// kotlinc lowers context receivers to leading value parameters; krusty models them the same way,
    /// so they are ordinary params for the body/signature, and this count lets the call-site resolver
    /// fill them IMPLICITLY from the enclosing context (an implicit receiver / an outer context param)
    /// instead of from positional arguments. `0` for a function without context parameters.
    pub context_count: usize,
    pub ret: Option<TypeRef>,
    pub body: FunBody,
    /// Generic type-parameter names (`fun <T, U> …`), erased to `Any`/`Object`.
    pub type_params: Vec<String>,
    /// Declared non-`Any` upper bounds (`fun <T: Int> …` → `("T", Int)`). A PRIMITIVE bound makes the
    /// parameter specialized to that primitive (kotlinc emits `(I)I`, not `(Object)Object`), like a
    /// value class's underlying type — see `ClassDecl::type_param_bounds`.
    pub type_param_bounds: Vec<(String, TypeRef)>,
    /// Subset of `type_params` that carry an `Any` upper bound (`T: Any`) — non-nullable on JVM.
    pub non_null_type_params: crate::fx_hash::HashSet<String>,
    /// Subset of `type_params` declared `reified` (only meaningful on an `inline` function): the body
    /// may use them concretely (`is T`, `as T`, `T::class`) and codegen specializes them per call.
    pub reified_type_params: crate::fx_hash::HashSet<String>,
    pub span: Span,
    /// [`Self::span`] widened to the member's modifiers and annotations, which is where kotlinc
    /// starts a diagnostic about the declaration's inferred type. Only a class member records its
    /// modifier prefix; any other function starts at its keyword, as [`Self::span`] does.
    pub declaration_span: Span,
    /// Exact span of the declaration's NAME. Kotlin diagnostics about a declaration as a whole
    /// point here, not at its keyword.
    pub name_span: Span,
    /// Source range from `fun` through the optional `where` clause, excluding the body.
    pub signature_span: Span,
    /// Exact span of the `override` modifier. Present exactly when [`Self::is_override`] is true.
    pub override_span: Option<Span>,
    /// Span of the `context` keyword introducing a `context(…)` clause. Present exactly when
    /// [`Self::context_count`] is non-zero; a diagnostic about the clause is anchored here.
    pub context_span: Option<Span>,
    /// Exact span of the `operator` modifier. Present exactly when [`Self::is_operator`] is true.
    pub operator_span: Option<Span>,
    /// Source span of a `tailrec` modifier, for the diagnostic that rejects it on an open member.
    pub tailrec_span: Option<Span>,
    /// 1-based source line of the `fun` declaration (from `span.lo`), for its `LineNumberTable`.
    /// 0 = unknown (no debug table emitted). Filled by the same parser post-pass as `Class::decl_line`.
    ///
    /// NOTE: for an EXPRESSION body the post-pass rewrites this to the expression's line (kotlinc
    /// maps the method's entry there); the unrewritten declaration line lives in [`Self::sig_line`].
    pub decl_line: u32,
    /// 1-based source line of the declaration ITSELF (`span.lo`), never body-rewritten. kotlinc maps
    /// a `$default` stub's entry pc to this line, which differs from [`Self::decl_line`] exactly when
    /// an expression body starts on a later line than the signature. Filled by the same post-pass.
    pub sig_line: u32,
    /// The lines the body ENDS on. Filled by the same parser post-pass as `decl_line`.
    pub body_lines: FunBodyLines,
    /// Bit-packed `is_inline`/`is_final`/`is_open`/`is_override`/`is_abstract`/`is_suspend`/`is_tailrec`/
    /// `is_operator`/`is_infix` (read via the accessors below).
    /// `is_final` — `final`, cannot be overridden. `is_open` — `open`/`override` without `final`, so the
    /// JVM backend must NOT emit `ACC_FINAL`. `is_override` — the member MUST match a supertype member.
    /// `is_abstract` — no body, only valid in an abstract class/interface. `is_suspend` — a coroutine,
    /// lowered CPS with a trailing `Continuation`. `is_tailrec` — a self-recursive tailrec rewritten to a
    /// loop. `is_inline`/`is_operator` — the `inline`/`operator` modifiers.
    pub flags: FdFlags,
    /// Declaration visibility (`public`/`internal`/`protected`/`private`; `public` by default).
    /// Public/internal/protected functions get `Intrinsics.checkNotNullParameter` guards on their
    /// non-null reference parameters (kotlinc does); private ones do not (read via `visibility.is_private()`).
    pub visibility: Visibility,
    /// Simple names of annotations applied to this function (`@Composable fun f()` → `["Composable"]`),
    /// mirroring `ClassDecl.annotations`. Used by the compiler-extension surface (`crate::plugins`) to
    /// find annotated functions.
    pub annotations: Vec<AnnotationRef>,
    /// The argument expressions of each annotation in [`Self::annotations`] (same order/length),
    /// mirroring `ClassDecl::annotation_args`. `@JvmName("gNullable")` reads its bytecode name here.
    pub annotation_args: Vec<Vec<ExprId>>,
}

impl FunDecl {
    /// Number of leading context parameters that have source-level value names. Legacy
    /// `context(A, B)` receivers are represented by leading `_` parameters in the transient AST,
    /// but they remain receiver slots rather than lexical values. The distinction is finalized in
    /// the callable header before this syntax is released.
    pub(crate) fn context_value_count(&self) -> usize {
        self.params
            .iter()
            .take(self.context_count)
            .filter(|parameter| parameter.name != "_")
            .count()
    }

    pub(crate) fn has_callable_inline_extension_body(&self) -> bool {
        // Emit the inline fn as a REAL (static) method too, like kotlinc does — a separate
        // compilation can then resolve and splice it. Type parameters (incl. `reified`) are fine:
        // the emitted body is erased, callers splice with call-site bindings. (A reified fn whose
        // BODY uses the parameter would need kotlinc's reifiedOperationMarker to fault direct
        // calls — not modeled; krusty callers always splice or bail.) Scoped to EXTENSIONS with
        // value-typed parameters: broader emission reshapes cross-module inline resolution in
        // ways the splice machinery doesn't cover (defaults, captures, non-local-return lambdas).
        self.is_inline()
            && self.receiver.is_some()
            && self.params.iter().all(|parameter| {
                parameter.ty.name != "<fun>"
                    && parameter.ty.fun_params.is_empty()
                    && !parameter.ty.fun_suspend()
            })
    }
    #[inline]
    pub fn is_inline(&self) -> bool {
        self.flags.has(FdFlags::IS_INLINE)
    }
    #[inline]
    pub fn is_final(&self) -> bool {
        self.flags.has(FdFlags::IS_FINAL)
    }
    #[inline]
    pub fn is_open(&self) -> bool {
        self.flags.has(FdFlags::IS_OPEN)
    }
    #[inline]
    pub fn is_override(&self) -> bool {
        self.flags.has(FdFlags::IS_OVERRIDE)
    }
    /// Whether the declaration wrote a visibility modifier. An `override` without one takes the
    /// overridden member's visibility instead of defaulting to `public`.
    #[inline]
    pub fn has_visibility_modifier(&self) -> bool {
        self.flags.has(FdFlags::HAS_VISIBILITY_MODIFIER)
    }
    #[inline]
    pub fn is_abstract(&self) -> bool {
        self.flags.has(FdFlags::IS_ABSTRACT)
    }
    #[inline]
    pub fn is_suspend(&self) -> bool {
        self.flags.has(FdFlags::IS_SUSPEND)
    }
    #[inline]
    pub fn is_tailrec(&self) -> bool {
        self.flags.has(FdFlags::IS_TAILREC)
    }
    #[inline]
    pub fn is_operator(&self) -> bool {
        self.flags.has(FdFlags::IS_OPERATOR)
    }
    #[inline]
    pub fn is_infix(&self) -> bool {
        self.flags.has(FdFlags::IS_INFIX)
    }
    #[inline]
    pub fn is_companion_extension(&self) -> bool {
        self.flags.has(FdFlags::IS_COMPANION_EXTENSION)
    }
    /// Declared inside a `companion { … }` block rather than written as `companion fun C.f()`.
    /// Both resolve alike; only a block member is a static member of its classifier.
    #[inline]
    pub fn is_companion_block_member(&self) -> bool {
        self.flags.has(FdFlags::IS_COMPANION_BLOCK_MEMBER)
    }
    /// The `external` modifier. krusty does not implement an external body; the modifier is
    /// recorded because a declaration diagnostic renders it.
    #[inline]
    pub fn is_external(&self) -> bool {
        self.flags.has(FdFlags::IS_EXTERNAL)
    }
    /// The `actual` modifier. It is semantically inert — actualization matches by shape, not by the
    /// keyword — and is recorded because an `actual` that actualizes nothing is an error.
    #[inline]
    pub fn is_actual(&self) -> bool {
        self.flags.has(FdFlags::IS_ACTUAL)
    }
}

/// A primary-constructor parameter that is also a property (`val`/`var name: Type`).
/// v0: property types are restricted to the primitive/String `Ty` set (no class-typed members yet).
#[derive(Clone, Debug)]
pub struct PropParam {
    pub name: String,
    pub ty: TypeRef,
    /// `true` for a `vararg` primary-constructor parameter — its declared element type `ty` is exposed
    /// as `Array<ty>` (a backing field/property of the array type); callers pack trailing arguments.
    pub is_vararg: bool,
    pub is_var: bool,
    /// `true` for a `val`/`var` parameter (a property → backing field + accessor); `false` for a
    /// plain constructor parameter (in scope for `init`/body-property initializers, but not a field).
    pub is_property: bool,
    /// A script's constructor parameter. It only reaches the template's constructor: the script's
    /// statements are not in its scope, and see the template's member of the same name instead.
    pub is_script_parameter: bool,
    /// `true` for a primary-constructor property that wrote `actual`. A constructor property is a
    /// declaration of its own, so it actualizes — or fails to actualize — independently of the
    /// classifier whose header declares it.
    pub is_actual: bool,
    pub is_override: bool,
    /// The constructor parameter explicitly wrote `open`. [`Self::is_open`] also includes an
    /// `override` without `final`, so it cannot answer diagnostics about the written modifier.
    pub has_open_modifier: bool,
    /// `open` or `override` without `final`.
    pub is_open: bool,
    /// The declaration wrote `final`.
    pub is_final: bool,
    /// Declaration visibility (`public` by default), from the constructor-parameter modifier list.
    /// A `private` property's backing field gets NO accessor (kotlinc reads it directly in-class), so
    /// the accessor synthesis skips it; `internal`/`protected` currently accessor like `public`.
    pub visibility: Visibility,
    /// Whether the constructor-parameter modifier list wrote a visibility keyword. An `override`
    /// property without one keeps the overridden member's visibility.
    pub has_visibility_modifier: bool,
    /// Default value (`class C(val x: Int = 5)`). Used to synthesize a no-arg constructor when
    /// all primary-constructor parameters have defaults.
    pub default: Option<ExprId>,
    /// Simple names of annotations on this constructor parameter (`@SerialName("x") val a` →
    /// `["SerialName"]`); empty for none. Read by the compiler-extension surface.
    pub annotations: Vec<AnnotationRef>,
    /// The argument expressions of each annotation in `annotations` (same order/length) — kept so an
    /// extension can const-fold a value (`@SerialName("$prefix.bar")`). Empty inner vec for a no-arg
    /// annotation.
    pub annotation_args: Vec<Vec<ExprId>>,
    /// Source span of the parameter name (zero when synthesized, e.g. an inner class's captured
    /// outer). Filled by the parser; the post-pass derives `decl_line` from it.
    pub span: Span,
    /// The whole parameter declaration: its modifiers and annotations through its type or default.
    /// A diagnostic about the declaration as a whole starts here, which is where kotlinc puts it.
    pub declaration_span: Span,
    /// 1-based source line of this parameter (0 = unknown). kotlinc's primary-constructor
    /// `LineNumberTable` maps each property parameter's field store to the parameter's own line.
    pub decl_line: u32,
    /// 1-based source line where this parameter's DECLARATION starts, ANNOTATIONS INCLUDED
    /// (0 = unknown). [`Self::decl_line`] is the `val`/`var` line; the two differ exactly when an
    /// annotation sits on its own line above it.
    ///
    /// kotlinc maps the primary constructor's store of this property to THIS line, while the
    /// property's own getter keeps [`Self::decl_line`] — measured against kotlinc 2.4.10, which
    /// also leaves a BODY property's initializer store on its `val` line. So the two facts are both
    /// needed and neither can stand in for the other.
    pub decl_start_line: u32,
}

/// One entry of an `enum class` (`RED(0xFF0000) { override fun m() = … }`). Groups what were parallel
/// `Vec`s keyed by entry index (name / constructor args / per-entry-body methods / per-entry-body
/// properties), so an entry's four facets can't desync.
#[derive(Clone, Debug)]
pub struct AstEnumEntry {
    /// Entry name (`RED`).
    pub name: String,
    /// Source span of the entry name.
    pub span: Span,
    /// Whole entry as PSI ranges it: from the first comment bound before the first annotation or
    /// name, through the entry's `,` or `;` and the comments that trail it on that line.
    pub declaration_span: Span,
    /// 1-based source line of the entry, filled by the parser post-pass (0 = unknown). kotlinc gives
    /// each entry's construction in `<clinit>` its own `LineNumberTable` entry.
    pub decl_line: u32,
    /// Simple names of annotations on this constant (`@SerialName("x") RED` → `["SerialName"]`),
    /// parallel to `annotation_args`. Emitted onto the enum's static field (per JVM retention).
    pub annotations: Vec<AnnotationRef>,
    /// The argument expressions of each annotation in `annotations` (same order/length).
    pub annotation_args: Vec<Vec<ExprId>>,
    /// Whether the entry wrote a constructor call (`RED()`), as opposed to `RED`.
    pub explicit_call: bool,
    /// Constructor arguments (`RED(0xFF0000)` → the two arg expr ids); empty for `RED` with no args.
    pub args: Vec<ExprId>,
    /// Per-argument name for a NAMED argument (`RED(rgb = 0xFF0000)`), parallel to `args`; `None` for
    /// a positional argument. Lets the lowering reorder named/omitted arguments to constructor order.
    pub arg_names: Vec<Option<String>>,
    /// Per-entry class-body method overrides (`RED { override fun m() = … }`) — the anonymous subclass
    /// kotlinc emits as `Enum$RED`. Empty when the entry has no body.
    pub methods: Vec<FunDecl>,
    /// Per-entry class-body properties (`RED { val y = … }`) — backing fields + getters on the
    /// `Enum$RED` subclass. Empty when the entry has none.
    pub props: Vec<PropDecl>,
    /// Source-ordered property initializers and `init` blocks of the entry's anonymous subclass.
    pub init_order: Vec<ClassInit>,
}

pub type ClassTypeParameters = crate::types::TypeParameters<Vec<(String, TypeRef)>>;

impl std::ops::Deref for ClassDecl {
    type Target = ClassTypeParameters;

    fn deref(&self) -> &Self::Target {
        &self.type_parameters
    }
}

#[derive(Clone, Debug)]
pub struct ClassDecl {
    pub name: String,
    /// Declaration visibility (`public` by default).
    pub visibility: Visibility,
    /// Simple names of annotations applied to the class (`@Serializable` → `["Serializable"]`).
    /// Used by the compiler-extension surface (`crate::plugins`) to find annotated declarations.
    pub annotations: Vec<AnnotationRef>,
    /// The argument expressions of each annotation in `annotations` (same order/length) — kept so an
    /// extension can read an annotation's value (`@Serializable(with = X::class)`). Empty inner vec for
    /// a no-arg annotation.
    pub annotation_args: Vec<Vec<ExprId>>,
    /// Generic type-parameter names (`class C<T>`), erased to `Any`/`Object`.
    pub type_parameters: ClassTypeParameters,
    /// Context parameters declared on this classifier, in source order. These are semantic
    /// constructor inputs and implicit receivers of every instance body; they are not ordinary
    /// primary-constructor parameters or properties.
    pub context_params: Vec<Param>,
    /// Source names of enclosing declaration type parameters visible to a parser-hoisted local or
    /// anonymous classifier. These are uses of the enclosing declarations' semantic parameters,
    /// never declarations owned by this classifier. Pass 1 consumes this compact lexical inventory
    /// while assigning stable identities; it does not survive as body syntax.
    pub lexical_type_parameter_captures: Vec<String>,
    /// Declared non-`Any` upper bounds (`<T: String>` → `("T", String)`). A value class's underlying
    /// type parameter erases to its bound (`value class S<T: String>(val x: T)` → `String`), like kotlinc.
    pub props: Vec<PropParam>,
    /// Member functions declared in the class body (instance methods). v0: no secondary ctors.
    pub methods: Vec<FunDecl>,
    /// The nested singleton declaration introduced by `companion object`, if present. Its members,
    /// properties, initialization, and supertypes live on that ordinary [`ClassDecl`]; this edge only
    /// records Kotlin's outer-class-to-companion-value relationship.
    pub companion: Option<DeclId>,
    /// The PRIMARY constructor's declared visibility (`class C protected constructor(…)`) —
    /// `Public` when unmodified. Carried into `@Metadata` `Constructor.flags`; a protected one
    /// also reaches the JVM `<init>` access flags.
    pub primary_ctor_visibility: Visibility,
    /// Span of an explicit primary-constructor visibility modifier. The data-copy visibility
    /// migration diagnostic points at the modifier rather than the whole constructor.
    pub primary_ctor_visibility_span: Option<Span>,
    /// Properties declared in the class *body* (`class C { val x = … }`) — backing field + accessor,
    /// initialized in the primary constructor.
    pub body_props: Vec<PropDecl>,
    /// Constructor init steps in source order: a body-property initializer (index into `body_props`)
    /// or an `init { … }` block.
    pub init_order: Vec<ClassInit>,
    /// The declaration kind (plain class / interface / object / enum / annotation). One field instead
    /// of parallel `is_*` booleans; read it through the `is_*` accessor methods.
    pub kind: ClassKind,
    /// This classifier has exactly one language-level value. `object` is not a separate classifier
    /// kind; it is an ordinary class declaration with a singleton instance capability.
    pub singleton: bool,
    /// `data class` — synthesizes equals/hashCode/toString/componentN/copy.
    pub is_data: bool,
    /// `inline class` or `value class`. A legacy `inline class`, and a `value class` whose
    /// resolved annotation is `kotlin.jvm.JvmInline`, is unboxed. A `value class` without that
    /// annotation is a boxed class when `FullValueClasses` is enabled.
    pub is_value: bool,
    /// Span of the `value` keyword. Absent for a legacy `inline class` and for an ordinary class.
    /// The missing-`@JvmInline` diagnostic points here.
    pub value_modifier_span: Option<Span>,
    /// Span of the primary constructor's parameter list, `(` through `)`. Absent when the class
    /// writes no parameter list.
    pub primary_constructor_parameters_span: Option<Span>,
    /// Span of the primary constructor's signature: its `constructor` keyword when written,
    /// otherwise its `(`, through the `)`. Absent when the class writes no
    /// parameter list; a declaration-level constructor diagnostic then names the class.
    pub primary_constructor_signature_span: Option<Span>,
    /// `enum class Name { A, B }` — the entries in declaration order (extends `java/lang/Enum`). Each
    /// [`AstEnumEntry`] carries its own name / constructor args / body methods / body properties.
    pub enum_entries: Vec<AstEnumEntry>,
    /// `fun interface Name { fun m(…): R }` — a SAM (single-abstract-method) interface; a lambda is
    /// convertible to it.
    pub is_fun_interface: bool,
    /// Inheritance modality (`final` / `open` / `abstract` / `sealed`). Replaces the old
    /// `is_open` + `is_abstract` + `is_sealed` booleans; read via the `is_open()` / `is_abstract()` /
    /// `is_sealed()` accessors (which preserve the prior bool semantics, incl. `sealed ⟹ abstract+open`).
    pub modality: Modality,
    /// The declaration wrote `final`. [`Self::modality`] is `Final` by default too; a compiler
    /// plugin that changes the default modality (all-open) keeps an explicit one.
    pub final_modifier: bool,
    /// `inner class` — captures the enclosing instance: emitted with a synthetic `this$0` field of the
    /// outer type (the first field + first constructor parameter). `Some(outer_class_simple_name)`.
    pub inner_of: Option<String>,
    /// Implemented interface names from a supertype list (`class C : I1, I2`).
    /// Implemented interfaces (NOT the base class — that's `base_class`), each as a full `TypeRef` so its
    /// type arguments are preserved (`Operation<Result<Int>>`), for the class `Signature` attribute and
    /// any downstream generic-supertype reasoning. Read `.name` for the bare simple name.
    pub supertypes: Vec<TypeRef>,
    /// Interface delegations in exact source order. Every delegate is an expression, including the
    /// syntactically bare `by value` form; later phases must never reconstruct that value from its
    /// spelling. A bare spelling is retained only while AST syntax exists so Pass 1 can recognize a
    /// direct primary-constructor parameter without opening an ordinary body.
    pub interface_delegations: Vec<InterfaceDelegation>,
    /// A base-class supertype `: Base(args)` (name + constructor arguments), if any.
    pub base_class: Option<String>,
    /// Source span of the base-class reference itself (`Base` above), retained for diagnostics.
    pub base_class_span: Option<Span>,
    pub base_type_args: Vec<TypeRef>,
    pub base_args: Vec<ExprId>,
    /// Secondary constructors: `constructor(params) : this/super(args) { body }`.
    pub secondary_ctors: Vec<SecondaryCtor>,
    /// Nested type-alias declarations in source order. They remain declarations even when later
    /// semantic phases cannot yet make the alias visible from the enclosing classifier.
    pub type_aliases: Vec<TypeAliasDecl>,
    /// Annotation names on the primary constructor. `None` means there is no primary constructor;
    /// `Some([])` is an implicit or unannotated primary constructor.
    pub primary_ctor_annotations: Option<Vec<AnnotationRef>>,
    /// Argument expressions of [`Self::primary_ctor_annotations`], positionally parallel to it — the
    /// same `(annotation, args)` pairing every other declaration's annotations carry.
    pub primary_ctor_annotation_args: Vec<Vec<ExprId>>,
    pub span: Span,
    /// Exact span of the classifier's NAME, like [`FunDecl::name_span`].
    pub name_span: Span,
    /// 1-based source line of the class declaration (from `span.lo`), for the `LineNumberTable` of
    /// kotlinc's synthesized members (ctor/accessors), which all map to the class's declaration line.
    /// 0 = unknown (no debug tables emitted). Filled by a parser post-pass.
    pub decl_line: u32,
    /// 1-based source line where the DECLARATION starts, ANNOTATIONS INCLUDED (0 = unknown).
    /// [`Self::decl_line`] is the class HEADER line; the two differ exactly when an annotation sits
    /// on its own line above the header. kotlinc maps the primary constructor's `super()` call to
    /// this line and its trailing `return` back to the header line, so both are needed.
    pub decl_start_line: u32,
    /// 1-based source line where the declaration ends (0 = unknown). For a class body this is the
    /// closing `}`; for a bodyless declaration it is the line containing the final header token.
    /// Filled by the same parser post-pass as [`Self::decl_line`].
    pub decl_end_line: u32,
    /// The lines the primary constructor's own declaration owns, rewritten from token offsets by
    /// the post-pass that fills `decl_line`. All 0 when the header wrote no constructor.
    pub primary_ctor_lines: PrimaryCtorLines,
    /// The file-level declarations this classifier's `companion { … }` blocks introduced, in
    /// source order. They are hoisted beside the classifier, which remains their lexical owner.
    pub companion_block_members: Vec<CompanionBlockMember>,
}

/// A declaration a classifier's `companion { … }` block introduced.
#[derive(Clone, Copy, Debug)]
pub struct CompanionBlockMember {
    pub declaration: DeclId,
    /// The member's own `private` modifier: kotlinc reports there a private member its classifier
    /// cannot declare.
    pub private_modifier: Option<Span>,
}

#[derive(Clone, Debug)]
pub struct InterfaceDelegation {
    /// Exact ordinal of the delegated interface in [`ClassDecl::supertypes`]. The parser records
    /// this structural relationship while consuming the supertype list, before aliases or names
    /// can be normalized independently. `None` is reserved for malformed `Base(...) by value`
    /// syntax, which is not an interface-delegation edge.
    pub supertype: Option<u32>,
    pub interface: String,
    pub value: ExprId,
    pub bare_name: Option<String>,
    pub has_primitive_type_argument: bool,
}

/// What a declaration *is*. Mutually exclusive at the source level (`data`/`value` are modifiers on a
/// `Class`, `fun interface` is `Interface` + `is_fun_interface`). An `annotation class` compiles to a
/// JVM interface, but the front end keeps it distinct from `Interface` — `is_interface()` is `false`
/// for it (matching the parser, which never set `is_interface` on annotations).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassKind {
    Class,
    Interface,
    /// `enum class Name { A, B }` — extends `java/lang/Enum`.
    Enum,
    /// `annotation class` — emitted as an interface extending `java/lang/annotation/Annotation`;
    /// instantiation (`A("x")`) synthesizes a `<facade>$annotationImpl$A$0` impl class.
    Annotation,
}

/// A class's inheritance modality. One field instead of parallel `is_open`/`is_abstract`/`is_sealed`
/// booleans (which encoded `sealed ⟹ abstract` and `sealed ⟹ open` only by convention). Read through
/// the accessor methods, which reproduce the old boolean values exactly.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Modality {
    /// `final` (the Kotlin default) — cannot be subclassed.
    #[default]
    Final,
    /// `open` — may be subclassed, but is not `abstract`.
    Open,
    /// `abstract` — not `final`; carries `ACC_ABSTRACT`.
    Abstract,
    /// `sealed` — abstract, open, and its subclasses are all known in this module.
    Sealed,
}

impl Modality {
    /// `abstract` OR `sealed` — both carry `ACC_ABSTRACT` (matches the old `is_abstract` bool).
    pub fn is_abstract(self) -> bool {
        matches!(self, Modality::Abstract | Modality::Sealed)
    }
    /// `open` OR `sealed` — subclassable without `abstract` (matches the old `is_open` bool, which the
    /// parser set as `sealed || open` and NOT for a bare `abstract`).
    pub fn is_open(self) -> bool {
        matches!(self, Modality::Open | Modality::Sealed)
    }
    /// Specifically `sealed`.
    pub fn is_sealed(self) -> bool {
        matches!(self, Modality::Sealed)
    }
    pub fn is_final(self) -> bool {
        matches!(self, Modality::Final)
    }
}

impl ClassDecl {
    pub fn type_params(&self) -> &Vec<String> {
        &self.type_parameters.type_params
    }

    pub fn type_param_bounds(&self) -> &Vec<(String, TypeRef)> {
        &self.type_parameters.type_param_bounds
    }

    pub fn type_param_variances(&self) -> &Vec<crate::types::TypeVariance> {
        &self.type_parameters.type_param_variances
    }

    /// `abstract` or `sealed` (both carry `ACC_ABSTRACT`).
    pub fn is_abstract(&self) -> bool {
        self.modality.is_abstract()
    }
    /// `open` or `sealed` (subclassable without `abstract`).
    pub fn is_open(&self) -> bool {
        self.modality.is_open()
    }
    /// Specifically `sealed`.
    pub fn is_sealed(&self) -> bool {
        self.modality.is_sealed()
    }
    pub fn is_final(&self) -> bool {
        self.modality.is_final() && !self.is_interface()
    }
    pub fn is_interface(&self) -> bool {
        self.kind == ClassKind::Interface
    }
    pub fn is_singleton(&self) -> bool {
        self.singleton
    }
    pub fn is_enum(&self) -> bool {
        self.kind == ClassKind::Enum
    }
    pub fn is_annotation(&self) -> bool {
        self.kind == ClassKind::Annotation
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

/// A primary-constructor init step (source-ordered): a body-property initializer or an `init` block.
#[derive(Clone, Debug)]
pub enum ClassInit {
    PropInit(usize), // index into ClassDecl.body_props
    Block(ExprId),   // an `init { … }` block expression
}

/// The syntax an `init { … }` block carries besides its body.
#[derive(Clone, Debug)]
pub struct InitBlockHeader {
    /// The `init` keyword. A diagnostic about an initializer block points at it, which the block
    /// expression's own span (the `{`) does not cover.
    pub keyword: Span,
    /// Annotations written before `init`, with their argument expressions in parallel.
    pub annotations: Vec<AnnotationRef>,
    pub annotation_args: Vec<Vec<ExprId>>,
}

#[derive(Clone, Debug)]
pub struct ExplicitBackingField {
    pub ty: Option<TypeRef>,
}

/// Where a property's written accessor headers start and end, each a 1-based line (0 = none).
/// A visibility-only accessor has a header and no body, but its keyword still supplies its end.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AccessorLines {
    pub getter: u32,
    pub setter: u32,
    /// The line each such accessor's body ends on, as [`FunBodyLines::end`].
    pub getter_end: u32,
    pub setter_end: u32,
    /// The last line of the whole property declaration, its accessors included.
    pub declaration_end: u32,
}

/// A top-level `val`/`var` property: `val name: Type = init`.
#[derive(Clone, Debug)]
pub struct PropDecl {
    pub name: String,
    /// Annotations on the property declaration. Their source spelling is retained only until the
    /// signature pass resolves each occurrence to a classifier identity.
    pub annotations: Vec<AnnotationRef>,
    /// Argument expressions of each annotation in [`Self::annotations`] (same order/length; an empty
    /// inner vec for a no-argument annotation), mirroring [`ClassDecl::annotation_args`].
    pub annotation_args: Vec<Vec<ExprId>>,
    /// Parameters from a preceding `context(...)` clause.
    pub context_params: Vec<Param>,
    /// 1-based source line of the declaration, filled by the parser post-pass (0 = unknown).
    pub decl_line: u32,
    /// 1-based source lines of written accessor declarations and their ends, filled by the same
    /// post-pass (0 = absent or unknown). An accessor is a declaration in its own right, so kotlinc
    /// anchors what it generates for one (a value class's interface entry) on this line.
    pub accessor_lines: AccessorLines,
    /// Declaration visibility (`public` by default). A `private set` narrows only the SETTER — that
    /// lives on [`PropAccessor::visibility`]; this is the property's (getter's) visibility.
    pub visibility: Visibility,
    /// Whether the declaration wrote a visibility modifier. An `override` property without one
    /// keeps the overridden member's visibility instead of defaulting to `public`.
    pub has_visibility_modifier: bool,
    /// Generic type parameters declared on an EXTENSION property (`val <T> Array<T>.length: Int`),
    /// scoped over the receiver, declared type, and accessor bodies. Erased to `Any` like a function's.
    pub type_params: Vec<String>,
    /// Declared non-`Any` upper bounds for [`type_params`] (`<T: Number>`), parallel to a function's.
    pub type_param_bounds: Vec<(String, TypeRef)>,
    /// Property type parameters declared `reified`. Their inline accessor bodies may use concrete
    /// type operations such as `T::class`, exactly like an inline function body.
    pub reified_type_params: crate::fx_hash::HashSet<String>,
    /// Extension-property receiver type (`val String.foo: T` → `Some("String")`). The getter/setter
    /// are emitted as static `getFoo(Recv)`/`setFoo(Recv, T)` methods, like an extension function.
    pub receiver: Option<TypeRef>,
    pub ty: Option<TypeRef>,
    pub is_var: bool,
    /// `companion val/var C.name`: an associated extension declaration whose classifier receiver
    /// is a source lookup coordinate rather than a runtime value receiver.
    pub is_companion_extension: bool,
    /// Declared inside a `companion { … }` block: a static member of the receiver classifier,
    /// where a written `companion val C.name` is a static member of the file facade.
    pub is_companion_block_member: bool,
    /// `open` or `override` (without `final`) — the accessors are overridable, so the JVM backend
    /// must not emit `ACC_FINAL` on them (same rule as `FunDecl::is_open`).
    pub is_open: bool,
    /// The declaration wrote `final`.
    pub is_final: bool,
    pub is_override: bool,
    /// Span of the `override` modifier; present exactly when [`Self::is_override`] is.
    pub override_span: Option<Span>,
    /// No initializer was written for `None`. This is valid syntax for abstract, expect, external,
    /// lateinit, deferred, and accessor-defined properties; semantic validation decides whether the
    /// declaration context permits the omission.
    pub init: Option<ExprId>,
    /// `true` if declared `lateinit`.
    pub is_lateinit: bool,
    /// `true` if the source declaration carried the `external` modifier.
    pub is_external: bool,
    /// `true` if the source declaration carried the `expect` modifier.
    pub is_expect: bool,
    /// `true` if the source declaration carried the `actual` modifier. Inert semantically, but an
    /// `actual` that actualizes nothing is an error.
    pub is_actual: bool,
    /// A custom getter body (`val x: T get() = expr`/`get() { … }`). With no initializer and no
    /// `field` reference it is a computed property (no backing field); with an initializer or a
    /// `field` reference it reads the backing field.
    pub getter: Option<FunBody>,
    /// Whether a getter accessor was written at all. This distinguishes an absent accessor from an
    /// explicitly declared default/body-less accessor while keeping `getter` reserved for bodies.
    pub getter_declared: bool,
    /// Source span of a written getter's `get`/`get()` header — the keyword through its parameter
    /// list, excluding the body. `None` when no getter was written. An accessor is a declaration in
    /// its own right and a diagnostic about it points here, not at the property.
    pub getter_span: Option<Span>,
    /// Byte offset of the first annotation, modifier, or keyword in the getter declaration.
    /// Kept separate from [`Self::getter_span`], whose diagnostic contract begins at `get`.
    pub getter_declaration_start: u32,
    /// The getter carries the semantic `inline` modifier and must retain checked FIR for call sites.
    pub getter_inline: bool,
    /// An explicit getter return type (`get(): T`). Kept apart from the property's annotation so
    /// the checker can validate that both declarations agree.
    pub getter_ty: Option<TypeRef>,
    /// Annotations written directly on the getter (`@A get()`, `@A get`).
    pub getter_annotations: Vec<AccessorAnnotation>,
    /// `true` when the custom getter body references `field` — the property then has a real backing
    /// field even without an initializer (assignable once in a constructor), per Kotlin semantics.
    pub getter_reads_field: bool,
    /// A custom setter (`var x … set(v) { field = … }`) or a visibility-only setter (`private set`).
    pub setter: Option<PropAccessor>,
    /// `true` if declared `const val` — a compile-time constant. kotlinc inlines its value at use
    /// sites; krusty doesn't model that, so a const read across declaration order (a member reading a
    /// later const) would observe the uninitialized field. Used to bail such cases.
    pub is_const: bool,
    /// `true` if declared `abstract` — no backing field; emitted as an abstract `getX()` accessor that
    /// a subclass overrides.
    pub is_abstract: bool,
    /// `val x: T by <expr>` — a DELEGATED property. The expression is the delegate; reads route through
    /// `delegate.getValue(thisRef, property)` (and writes through `setValue`). `None` for a plain property.
    pub delegate: Option<ExprId>,
    /// Span of the `by` keyword introducing [`Self::delegate`]. Present exactly when that is.
    /// A diagnostic about the delegate's suitability AS a delegate is anchored here, which is where
    /// kotlinc puts it.
    pub delegate_by_span: Option<Span>,
    pub explicit_backing_field: Option<ExplicitBackingField>,
    /// From the `val`/`var` keyword through the end of the declaration.
    pub span: Span,
    /// [`Self::span`] widened to the member's modifiers and annotations, which is where kotlinc
    /// starts a diagnostic about the declaration as a whole. Only a class member records its
    /// modifier prefix; any other property starts at its keyword, as [`Self::span`] does.
    pub declaration_span: Span,
    /// Exact span of the property's NAME, like [`FunDecl::name_span`].
    pub name_span: Span,
}

impl PropDecl {
    /// Named context values are a prefix in the callable ABI; legacy context receivers use the
    /// parser-only `_` spelling and are materialized from receiver slots instead.
    pub(crate) fn context_value_count(&self) -> usize {
        self.context_params
            .iter()
            .filter(|parameter| parameter.name != "_")
            .count()
    }

    /// The type explicitly declared by either the property or its getter.
    pub fn declared_ty(&self) -> Option<&TypeRef> {
        self.ty.as_ref().or(self.getter_ty.as_ref())
    }
}

/// A property setter (or, in future, a non-default getter): its parameter name, optional body
/// (`None` = default accessor, e.g. `private set`), and its own visibility.
#[derive(Clone, Debug)]
pub struct PropAccessor {
    /// Setter parameter name (`set(value) { … }` → `"value"`); `None` for a default-bodied setter.
    pub param: Option<String>,
    /// Source span of the `set`/`set(v)` header — the keyword through its parameter list, excluding
    /// the body — mirroring [`PropDecl::getter_span`].
    pub span: Span,
    /// Byte offset of the first annotation, modifier, or keyword in this accessor declaration.
    /// [`Self::span`] deliberately remains the keyword-based diagnostic span.
    pub declaration_start: u32,
    /// `None` = default accessor body (just a visibility change); `Some` = explicit body.
    pub body: Option<FunBody>,
    /// The visibility modifier written on the accessor (`private set`, `protected set`); `None`
    /// when it has none and takes its property's.
    pub visibility: Option<Visibility>,
    /// The setter carries the semantic `inline` modifier and must retain checked FIR for call sites.
    pub is_inline: bool,
    /// Annotations written directly on the setter (`@A set(v)`, `@A set`).
    pub annotations: Vec<AccessorAnnotation>,
    /// Annotations on the setter's value parameter (`set(@A v)`).
    pub param_annotations: Vec<AccessorAnnotation>,
}

/// One annotation written on a property accessor or a setter's value parameter. `at` is the
/// offset of its `@`, where kotlinc anchors a diagnostic about the application as a whole.
#[derive(Clone, Debug)]
pub struct AccessorAnnotation {
    pub at: u32,
    pub annotation: AnnotationRef,
    pub arguments: Vec<ExprId>,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Fun(FunDecl),
    Class(ClassDecl),
    Property(PropDecl),
}

/// The exact source declaration that lexically encloses an anonymous-object construction.
/// Recorded before resolution so lowering can bind it once to a [`crate::ir::FunId`]; backends must
/// not reconstruct this relationship from generated class or method spellings.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AnonymousEnclosingFunction {
    TopLevel(DeclId),
    Member { class: DeclId, method: u32 },
}

/// Backend-neutral source provenance for a class declared in executable code.
///
/// `lexical_owner` is the exact source classifier whose class body owns the declaration, or
/// `None` for the file. `segments` are source declaration identities below that owner (function,
/// property, or local binding names). `ordinal` is the shared local-artifact sequence position for
/// an unnamed declaration. `parents` are the declarations it is nested in below that owner, outermost
/// first; local variables are not among them. No target separator, facade spelling, or synthetic
/// class name crosses this boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalClassNameProvenance {
    pub lexical_owner: Option<DeclId>,
    pub segments: Vec<String>,
    pub ordinal: Option<u32>,
    pub parents: Vec<crate::enclosing_declarations::EnclosingDeclaration>,
}

/// Where a body-local callable sits among the callables kotlinc lifts out of one declaration.
///
/// kotlinc numbers the lambdas and the name-clashing local functions it lifts in one sequence per
/// lexical owner and outermost declaration name (`container`: a function's name, a property's,
/// `<init>` for constructors and initializers, `<get-x>` for an accessor). `path` walks from that
/// declaration down to this callable, one step per enclosing local callable; each step's
/// `position` is its place in the source order of the sequence. Whether a lambda takes a place at
/// all depends on its type (a suspend lambda becomes a class instead), which only checking knows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiftingSite {
    pub owner: String,
    pub container: String,
    pub path: Vec<LiftingStep>,
}

/// A local delegated property's place in the callables and references kotlinc generates for it:
/// the lifting sites of its accessors, and its ordinal among its lexical class's local delegated
/// properties, which names its reflected property `<v#N>`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalDelegateProvenance {
    pub accessors: Vec<LiftingSite>,
    pub ordinal: u32,
}

/// One enclosing local callable of a [`LiftingSite`]: its semantic role, optional source name, and
/// position in the sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiftingStep {
    pub kind: crate::lifting_provenance::LiftingCallableKind,
    pub name: Option<String>,
    pub position: u32,
}

/// A top-level `expect` declaration and the keyword that introduced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpectDeclaration {
    pub declaration: DeclId,
    /// The `expect` modifier's own span, recorded where the parser consumed it.
    pub keyword: Span,
}

/// A member or index `++`/`--` the parser expanded into a block. The read and the write share
/// `operands`; lowering evaluates each runtime operand once. `value` binds the first read, the
/// optional `original` keeps it for a postfix value, `update` applies the operator to `value` and
/// `store` writes it back. Checked FIR rebuilds kotlinc's shape from these parts.
#[derive(Clone, Debug)]
pub struct IncDecAccess {
    pub operands: Vec<ExprId>,
    pub value: StmtId,
    pub original: Option<StmtId>,
    pub update: StmtId,
    pub store: StmtId,
    pub prefix: bool,
}

/// One explicit `<…>` list owned by the expression segment it applies to.
///
/// Type references and the complete list span are one parser product and survive or disappear
/// together when Pass 1 compacts expression identities. Semantic consumers use the slice view;
/// source diagnostics use [`Self::span`].
#[derive(Clone, Debug)]
pub struct CallTypeArguments {
    pub arguments: Vec<TypeRef>,
    pub span: Span,
}

impl std::ops::Deref for CallTypeArguments {
    type Target = [TypeRef];

    fn deref(&self) -> &Self::Target {
        &self.arguments
    }
}

impl<'a> IntoIterator for &'a CallTypeArguments {
    type Item = &'a TypeRef;
    type IntoIter = std::slice::Iter<'a, TypeRef>;

    fn into_iter(self) -> Self::IntoIter {
        self.arguments.iter()
    }
}

/// One parsed source file: its package, and arenas for every node kind.
#[derive(Default)]
pub struct File {
    /// The language-feature decisions the parser derives for this file.
    pub language: FileLanguagePolicy,
    pub package: Option<String>,
    pub is_script: bool,
    /// Common-source role supplied by the source-set driver, not parsed from Kotlin syntax.
    pub is_common: bool,
    /// Refined multiplatform fragment supplied by the source-set driver.
    pub fragment: Option<crate::source::SourceFragment>,
    /// Source imports in declaration order.
    pub import_paths: Vec<ImportPath>,
    /// Classifier references that are not retained by another AST node. Import entries are candidates
    /// until semantic resolution confirms that the imported declaration is a type.
    pub detached_type_refs: Vec<TypeRef>,
    /// Suppression names in force for a declaration annotation reference, keyed by its source offset.
    /// This keeps access diagnostics attached to the exact annotation occurrence instead of treating
    /// one declaration's `@Suppress` as file-wide.
    pub detached_type_ref_suppressions: crate::fx_hash::HashMap<u32, Vec<String>>,
    /// Annotations on one executable statement or expression. This remains transient parse state
    /// and is discarded with the active body AST after checking.
    pub statement_annotations: crate::fx_hash::HashMap<StmtId, Vec<UseSiteAnnotation>>,
    pub expression_annotations: crate::fx_hash::HashMap<ExprId, Vec<UseSiteAnnotation>>,
    /// Number of source lines, including a final empty line after a trailing newline.
    pub source_line_count: u32,
    pub decls: Vec<DeclId>,
    /// The class a Kotlin script compiles to: its declarations are the class's members and its
    /// statements are the class's initializers.
    pub script_class: Option<DeclId>,
    /// The initializer of the script class's `$$result` property: the expression the script ends
    /// with. It is checked as the statement it is written as, so an `if` without `else` is `Unit`.
    pub script_result: Option<ExprId>,
    /// The statement a Kotlin script ends with, when no declaration follows it. kotlinc reads it as
    /// the script's result position, where a `return` is prohibited.
    pub script_last_statement: Option<StmtId>,
    /// Top-level declarations carrying the `expect` modifier (multiplatform headers), each paired
    /// with the span of the KEYWORD that introduced it. Stable compact-header actualization
    /// excludes a matched declaration subtree before signature collection; an unmatched `expect`
    /// is rejected by frontend validation.
    ///
    /// The keyword travels with the declaration because every diagnostic about an `expect` points
    /// at it. Recovering it afterwards means searching the file's modifiers for the nearest one
    /// that ends before the declaration — a guess that has no answer when the declaration was
    /// synthesized, and a wrong one whenever two headers share a line.
    pub expect_decls: Vec<ExpectDeclaration>,
    /// Top-level declarations carrying the `actual` modifier, the mirror of [`Self::expect_decls`].
    /// An `actual` is otherwise inert; this records it so an `actual` with no `expect` to actualize
    /// can be rejected, which is an error in Kotlin.
    pub actual_decls: Vec<DeclId>,
    /// Indices into [`Self::type_alias_decls`] for aliases carrying `actual`. A `typealias` is not
    /// a `Decl`, so it cannot ride [`Self::actual_decls`] — and `actual typealias S = String` is
    /// exactly how an `expect class` is actualized, so it must be covered.
    pub actual_type_aliases: Vec<usize>,
    /// Every `expect` or `actual` MODIFIER keyword this file writes, with its own span — members
    /// included, since the two are legal only in a multiplatform project and the diagnostic points
    /// at the keyword rather than at the declaration it precedes.
    pub multiplatform_modifiers: Vec<(String, crate::diag::Span)>,
    /// Each `external` keyword written on an enum entry or a primary-constructor property, in
    /// source order.
    pub external_modifier_uses: Vec<ExternalModifierUse>,
    /// Each top-level or member declaration's modifier list, as written.
    pub declaration_prefixes: DeclarationPrefixes,
    pub decl_arena: Vec<Decl>,
    pub expr_arena: Vec<Expr>,
    pub stmt_arena: Vec<Stmt>,
    pub expr_spans: Vec<Span>,
    pub(crate) retained_expr_spans: crate::fx_hash::HashMap<ExprId, Span>,
    pub(crate) local_declarations: crate::fx_hash::HashSet<DeclId>,
    pub stmt_spans: Vec<Span>,
    pub(crate) span_index: span_index::SpanIndex,
    /// Sparse source locations for the value-introducing `=` associated with an expression: property
    /// and local initializers, parameter defaults, and assignment RHS expressions. Diagnostics point
    /// at Kotlin's operator location without retaining source text or adding a span field to every AST
    /// node. Keyed by the value expression's `ExprId`; absent for expression bodies and synthetic values.
    pub value_operator_spans: crate::fx_hash::HashMap<u32, Span>,
    /// `when` expressions whose subject is the variable declared in their parentheses
    /// (`when (val subject = value)`). The marker follows the `when`, not the surrounding block,
    /// so checked FIR can publish the declaration's resolved local identity.
    pub when_subject_variables: crate::fx_hash::HashSet<u32>,
    /// Assignment lvalue spans keyed by statement ID.
    pub assignment_target_spans: crate::fx_hash::HashMap<u32, Span>,
    /// `target.assign(value)` for `target = value`, the call kotlinc's assignment plugin makes of
    /// an assignment to an annotated `val`, keyed by statement ID.
    pub assignment_overload_calls: crate::fx_hash::HashMap<u32, ExprId>,
    /// Source-name spans keyed by the synthetic read expression made for `target op= value`.
    pub compound_assignment_read_spans: crate::fx_hash::HashMap<u32, Span>,
    /// The `init` keyword and declaration annotations of each initializer block, keyed by the
    /// block expression [`ClassInit::Block`] records.
    pub init_blocks: crate::fx_hash::HashMap<ExprId, InitBlockHeader>,
    /// Labels written on declaration statements (`label@ val …`, `label@ fun …`), keyed by the
    /// declaration statement. The value retains both spelling and exact label-token span.
    pub statement_labels: crate::fx_hash::HashMap<StmtId, (String, Span)>,
    /// `@` token spans of this file's `return@label`s.
    pub(crate) return_label_spans: ReturnLabelSpans,
    /// Parser-desugared member/index inc/dec blocks, keyed by the block expression.
    pub incdec_accesses: crate::fx_hash::HashMap<ExprId, IncDecAccess>,
    /// 1-based source line of each expression's start (parallel to `expr_spans`; 0 = unknown).
    /// Filled by the parser post-pass for the `LineNumberTable`.
    pub expr_lines: Vec<u32>,
    /// 1-based source line of each expression's syntactic anchor. Member access and calls use the
    /// selector name; other expressions use their start. Parallel to `expr_spans`.
    pub expr_source_lines: Vec<u32>,
    /// 1-based source line containing the end of each expression. Parallel to `expr_spans`.
    pub expr_end_lines: Vec<u32>,
    /// 1-based source line of each statement's start (parallel to `stmt_spans`; 0 = unknown).
    pub stmt_lines: Vec<u32>,
    /// 1-based source line of an assignment statement's LVALUE, keyed by statement ID: the line
    /// the member being written is named on, which is where the write's accessor dispatch belongs
    /// when the assignment spans several lines. Parallel to `assignment_target_spans`, and absent
    /// for every other statement form.
    pub assignment_target_lines: crate::fx_hash::HashMap<u32, u32>,
    /// Deferred local declarations written `val` (`val x: Int` assigned later). The statement stores
    /// them as mutable locals, since their initialization is an ordinary store; the checker's
    /// definite-assignment analysis allows that store exactly once.
    pub deferred_val_declarations: crate::fx_hash::HashSet<StmtId>,
    /// Name of each NAMED annotation argument, keyed by that argument's own `ExprId`
    /// (`@Deprecated("gone", level = HIDDEN)` → the `HIDDEN` expression maps to `"level"`).
    /// Sparse: a positional argument has no entry. Annotation elements have defaults and may be
    /// written in any order, so folding an applied annotation must bind by NAME where one is
    /// given — a positional zip would attach the value to the wrong element.
    pub annotation_arg_names: crate::fx_hash::HashMap<u32, String>,
    /// Per-`Expr::Call` argument names: keyed by the call's `ExprId`, parallel to its `args`
    /// (`None` = positional, `Some(name)` = `name = expr`). Absent ⇒ all positional.
    pub call_arg_names: crate::fx_hash::HashMap<u32, Vec<Option<String>>>,
    /// Calls produced by collection-literal syntax (`[a, b]`). The parser keeps the ordinary call
    /// operand layout so every expression walker remains uniform, while resolution replaces the
    /// provisional array-factory spelling with the expected classifier's selected `operator fun
    /// of`. This sparse marker is transient AST state and is discarded with the active parse unit.
    pub collection_literal_calls: crate::fx_hash::HashSet<u32>,
    /// Source span of each named argument's label, parallel to `call_arg_names`. Stored only for calls
    /// that have named arguments, so diagnostics can match Kotlin's label location without retaining
    /// source text or adding metadata to positional calls.
    pub call_arg_name_spans: crate::fx_hash::HashMap<u32, Vec<Option<Span>>>,
    /// Exact `(` locations for syntactically empty calls. For non-empty calls, diagnostics can point at
    /// the first argument; keeping this map sparse avoids adding location fields to every call node.
    pub empty_call_open_paren_spans: crate::fx_hash::HashMap<u32, Span>,
    /// Exact raw name locations for parsed member accesses, and for other name-bearing expressions
    /// whose member location cannot be recovered from the expression end (for example safe calls
    /// with argument lists). Parsed members retain this unconditionally so synthetic reads preserve
    /// the terminal segment's source provenance without spelling recovery.
    pub exact_member_name_spans: crate::fx_hash::HashMap<u32, Span>,
    /// Exact operator tokens the expression span cannot locate: the `..`/`..<`/`until`/`downTo` of a
    /// range value or membership test, and the `in`/`!in` a `contains` call (and its negation)
    /// stands for, which marks that call as kotlinc's `IN`/`NOT_IN` origin. Kept sparse.
    pub operator_token_spans: crate::fx_hash::HashMap<u32, Span>,
    /// The assignment tokens kotlinc's binary-expression diagnostic positioning searches.
    pub binary_reference_tokens: BinaryReferenceTokens,
    /// Callable references whose classifier receiver was written nullable (`A?::member`). The
    /// receiver expression still names classifier `A`; this sparse marker preserves the source type
    /// so extension-reference selection does not silently narrow it to `A`.
    pub nullable_callable_ref_receivers: crate::fx_hash::HashSet<u32>,
    /// Exact parser identities of `::class` expressions. A backticked callable named `class` is a
    /// different syntax form and is intentionally absent.
    pub class_literal_references: crate::fx_hash::HashSet<u32>,
    /// Dot spans for member expressions with trivia between `.` and the member name.
    pub non_adjacent_member_dot_spans: Vec<(u32, Span)>,
    /// `ExprId`s of `Expr::Call`s whose LAST argument is a SYNTACTIC trailing lambda (`f(a) { … }` /
    /// `f { … }`). A trailing lambda always binds to the callee's LAST parameter — preceding parameters
    /// without a positional argument take their defaults — so default-omission lowering must place it in
    /// the last slot, not the next free positional one (`f("x") { }` on `f(a, m = d, builder)` ⇒ `m`
    /// defaults, the lambda fills `builder`).
    pub call_has_trailing_lambda: crate::fx_hash::HashSet<u32>,
    /// End offset of the parenthesized portion of calls with trailing lambdas.
    pub trailing_call_close_paren_ends: crate::fx_hash::HashMap<u32, u32>,
    /// `ExprId`s of `Expr::Call`s produced from infix-call syntax (`a foo b`). The callee is still the
    /// ordinary `Member { receiver: a, name: "foo" }`, but resolver/lowering need the source form for
    /// primitive builtin names where Kotlin treats `a rem b` differently from `a.rem(b)`.
    pub infix_calls: crate::fx_hash::HashSet<u32>,
    /// Explicit type arguments on a call or classifier segment (`Foo<Int>()`, `E<Int>.entries`),
    /// keyed by the expression that owns the written list. Keeping its type references and exact
    /// `<…>` span in one retained value prevents compaction from remapping semantic input while
    /// leaving diagnostic syntax under an obsolete `ExprId`. Absent means no explicit arguments.
    pub call_type_args: crate::fx_hash::HashMap<u32, CallTypeArguments>,
    /// Outermost parentheses written around an expression (`((pkg)).f()` keeps the outer pair),
    /// keyed by the wrapped expression. Parentheses leave no AST node, but a parenthesized package
    /// qualifier is reported at them.
    pub parenthesized_expression_spans: crate::fx_hash::HashMap<u32, Span>,
    /// Qualifier expressions whose explicit type-argument list ends the postfix expression
    /// (`val u = Unit<Any>`). The selected classifier identity, not this syntax marker, decides
    /// whether the access is a deprecated or invalid singleton value access.
    pub standalone_type_argument_qualifiers: crate::fx_hash::HashSet<u32>,
    pub anonymous_object_classes: crate::fx_hash::HashMap<ExprId, DeclId>,
    /// Complete written annotation type syntax, including terminal and qualifier arguments,
    /// keyed by the annotation reference's start. Semantic binding retains its declaration separately.
    pub annotation_type_references: crate::fx_hash::HashMap<u32, TypeRef>,
    /// Anonymous class declaration → exact lexically enclosing source function.
    pub anonymous_object_enclosing_functions:
        crate::fx_hash::HashMap<DeclId, AnonymousEnclosingFunction>,
    /// Local/anonymous classifier declaration → backend-neutral lexical naming provenance.
    pub local_class_name_provenance: crate::fx_hash::HashMap<DeclId, LocalClassNameProvenance>,
    /// Each `suspend` function → the position its continuation takes in the generated-class
    /// sequence its enclosing scope numbers, 1-based in declaration order.
    ///
    /// The sequence is shared with the anonymous objects those bodies declare, and only the pass
    /// that numbers them can say which positions are left over. This is that pass's answer, carried
    /// as source provenance: a position in a declaration order, keyed by the declaration itself.
    /// The spelling built from it belongs to a backend.
    pub suspend_continuation_ordinals: crate::fx_hash::HashMap<AnonymousEnclosingFunction, u32>,
    /// The hoisted `Decl::Class` of each statement-position local class (`Stmt::LocalClass`). The
    /// declaration carries the class for signature collection and lowering; the STATEMENT is where
    /// the checker enters it, so that it is checked in the lexical scope it was written in rather
    /// than at file level.
    pub local_class_decls: crate::fx_hash::HashMap<StmtId, DeclId>,
    /// Hoisted local classifier declaration -> the source declaration whose lexical subtree
    /// contains it. This is a transient AST edge used while compact headers are built; it is not a
    /// parser coordinate or a Pass-2 body locator. Nested local functions remain part of their
    /// enclosing source declaration's bounded parse unit.
    pub local_class_enclosing_declarations: crate::fx_hash::HashMap<DeclId, DeclId>,
    /// Hoisted local class declaration -> exact non-declaration classifier scope that owns it.
    /// Enum entries have anonymous subclass scope (`Enum.ENTRY`) but no standalone `Decl`; retaining
    /// that parser-known owner lets signature resolution include entry-local nested classifiers.
    pub local_class_lexical_classifier_owners: crate::fx_hash::HashMap<DeclId, String>,
    /// Parser-hoisted nested classifier declared directly in an enum-entry body -> that entry's
    /// stable source range. This transient structural edge is consumed while declaration headers
    /// receive stable identities; it never survives Pass 1 or becomes semantic identity itself.
    pub enum_entry_nested_classifier_owners: crate::fx_hash::HashMap<DeclId, Span>,
    /// Nested types hoisted out of a local class during its parse, named by the path from that
    /// class (`Local.Inner`). They are requalified with it when it is given its final name.
    pub local_class_nested: crate::fx_hash::HashMap<StmtId, Vec<DeclId>>,
    /// Written simple name of each parser-hoisted nested classifier. Ownership is carried by
    /// declaration identities separately; consumers never split the hoisted qualified spelling.
    pub hoisted_classifier_source_names: crate::fx_hash::HashMap<DeclId, String>,
    /// Lexical owner of each classifier hoisted out of a classifier body (see `classifier_owners`).
    pub(crate) hoisted_classifier_owners: crate::fx_hash::HashMap<DeclId, DeclId>,
    /// Explicit parameter type annotations on a lambda literal (`{ x: Int, y -> … }`), keyed by the
    /// lambda's `ExprId`, parallel to its `params`. `None` for an unannotated parameter. Lets the
    /// checker type a *bare-value* lambda (`val f = { x: Int -> x*2 }`) from its own declared types
    /// when no expected function type drives them.
    pub lambda_param_types: crate::fx_hash::HashMap<u32, Vec<Option<TypeRef>>>,
    /// Source spans of lambda value parameters, keyed by the lambda expression and parallel to
    /// `Expr::Lambda::params`. Diagnostics for an expectation-free lambda belong to the written
    /// parameter, not to the whole literal.
    pub lambda_param_spans: crate::fx_hash::HashMap<u32, Vec<Span>>,
    /// How each parameter of a lambda literal was written, keyed by the lambda's `ExprId` and
    /// parallel to its `params`. Recorded only for a lambda with an `_` or a destructuring
    /// parameter; every other lambda's parameters are all [`LambdaParameterRole::Named`].
    pub lambda_parameter_roles: crate::fx_hash::HashMap<u32, Vec<LambdaParameterRole>>,
    /// Lambda literals with a source `->`, including the arity-zero form `{ -> body }`. An empty
    /// `params` vector otherwise means `{ body }`, which may acquire the implicit unary `it` from an
    /// expected function type; the explicit-arrow form must remain zero-arity.
    pub lambda_explicit_arrows: crate::fx_hash::HashSet<u32>,
    /// `ExprId.0` of each lambda that originated from an ANONYMOUS FUNCTION expression
    /// (`fun (x: Int): Int = …`). Unlike a plain lambda, a bare `return` inside an anonymous function is
    /// a LOCAL return (from the anonymous function itself), so the lowerer must compile its body's
    /// `return` as the closure method's own return rather than a non-local return of the enclosing fn.
    pub anon_fun_lambdas: crate::fx_hash::HashSet<u32>,
    /// Number of leading named context parameters on an anonymous function expression
    /// (`context(x: C) fun () = …`). They are physical leading parameters and ordinary named values
    /// in the body, while this count preserves the function type's context-receiver shape.
    pub anon_fun_context_count: crate::fx_hash::HashMap<u32, u32>,
    /// Backend-neutral naming provenance of each callable reference and each lambda, by expression
    /// id, from the file's local-class naming walk. A backend that realizes one as a class of its
    /// own (a suspend lambda's `SuspendLambda`) names it from this.
    pub callable_reference_provenance: crate::fx_hash::HashMap<u32, LocalClassNameProvenance>,
    /// The value each generated-class sequence the naming walk touched had before this file (or
    /// declaration unit) numbered anything in it. Settling the walk after resolution replays the
    /// same sequences from these positions.
    pub generated_class_sequence_starts: crate::fx_hash::HashMap<Vec<String>, u32>,
    /// Lifting provenance of each lambda literal, by expression id, from the file's local-function
    /// naming walk.
    pub lambda_lifting_sites: crate::fx_hash::HashMap<u32, LiftingSite>,
    /// Lifting provenance of each local function declaration, by statement id.
    pub local_function_lifting_sites: crate::fx_hash::HashMap<StmtId, LiftingSite>,
    /// Generation provenance of each local delegated property, by statement id.
    pub local_delegates: crate::fx_hash::HashMap<StmtId, LocalDelegateProvenance>,
    /// Declared receiver type of an anonymous extension function (`fun R.(x: A) { … }`), keyed by
    /// the desugared lambda's `ExprId.0`.
    pub anon_fun_receivers: crate::fx_hash::HashMap<u32, TypeRef>,
    /// `ExprId.0` of each lambda literal carrying the `suspend` modifier (`suspend { … }`). The
    /// checker types it as a `suspend (…) -> …` function type; the lowerer builds a
    /// `SuspendLambda` state machine for it instead of a plain `FunctionN` closure.
    pub suspend_lambdas: crate::fx_hash::HashSet<u32>,
    /// `ExprId.0` of each name reference written as underscores only and without back-ticks (`_`,
    /// `__`). Such a name is reserved: kotlinc reports its use once the reference resolves, so the
    /// checker consults this syntax fact rather than re-reading the spelling.
    pub unescaped_underscore_names: crate::fx_hash::HashSet<u32>,
    /// Start offset of each name written as underscores only and without back-ticks where the parser
    /// expected a name to declare. The checker reports such a declaration as reserved.
    pub unescaped_underscore_declarations: crate::fx_hash::HashSet<u32>,
    /// The EXPLICIT label a lambda literal was written with (`list.forEach outer@{ … }`), keyed by the
    /// lambda's `ExprId.0`. A labelled lambda REPLACES the implicit label (the callee's name) a
    /// `return@name` inside it targets, so the splicer must register `outer`, not `forEach`. Absent ⇒
    /// the lambda is unlabelled and keeps the implicit callee-name label.
    pub lambda_labels: crate::fx_hash::HashMap<u32, String>,
    /// kotlinc's implicit label of a lambda literal, keyed by the lambda's `ExprId.0`: the name of
    /// the innermost call it is written in (`parser::lambda_literals`). Absent for a lambda in a
    /// scope that names none. An explicit label in `lambda_labels` replaces it.
    pub lambda_call_labels: crate::fx_hash::HashMap<u32, String>,
    /// Parser-owned destructuring syntax retained for checking, lowering, and source diagnostics.
    pub destructuring: DestructuringSyntax,
    /// Context parameters written on a local property declaration, keyed by that declaration's
    /// statement id. Later semantic phases may reject the ownership form, but syntax and spans are
    /// retained by the parser.
    pub local_property_context_params: crate::fx_hash::HashMap<StmtId, Vec<Param>>,
    /// NAMED super-constructor arguments (`class D : Base(name = …, addr = …)`): the per-argument name
    /// (parallel to the class's `base_args`; `None` for a positional arg), keyed by the FIRST base
    /// argument's `ExprId.0`. The checker/lowerer reorder the base args to the base constructor's
    /// parameter order before use. Absent ⇒ all base args are positional.
    pub base_arg_names: crate::fx_hash::HashMap<u32, Vec<Option<String>>>,
    /// The callee name of a superclass constructor call (`Base` in `: pkg.Base(args)`), keyed by
    /// the start offset of the class's `base_class_span`. The call's access diagnostic is reported
    /// there, apart from the type reference's own.
    pub base_class_callee_spans: crate::fx_hash::HashMap<u32, Span>,
    /// Declared return type of an anonymous function (`fun (…): T = …`), keyed by the desugared
    /// lambda's `ExprId.0`. A block body that ends in `return` has body type `Nothing`, so the checker
    /// must take the function's type from this annotation, not from the (diverging) body value.
    pub anon_fun_ret: crate::fx_hash::HashMap<u32, TypeRef>,
    /// `typealias Name = Target` — maps alias simple name → target simple name.
    /// Generic type aliases are stored with the raw target name (type args erased).
    pub type_aliases: Vec<(String, String)>,
    /// Declared visibility of a `typealias` when NON-public (`internal typealias A = …`) — public
    /// aliases are absent. Feeds `@Metadata` `TypeAlias.flags`.
    pub type_alias_visibility: crate::fx_hash::HashMap<String, Visibility>,
    /// The `typealias` spelling recorded for a rewritten reference, keyed by that reference's span.
    /// Resolution does not consult this map: a use stays written, and the checker applies the alias
    /// selected by the classifier tower. Metadata abbreviation still accepts a spelling parked here
    /// when a later pass rewrites a target for its own template. A reference with no entry keeps
    /// [`TypeRef::name`].
    pub alias_spellings: crate::fx_hash::HashMap<Span, TypeRef>,
    /// Exact `in`/`out` keyword span for a projected type argument, keyed by that argument's type
    /// span. Diagnostics consume this parser-owned source fact instead of guessing an offset from
    /// the referenced type, which may be separated from the keyword by trivia.
    pub type_projection_spans: crate::fx_hash::HashMap<Span, Span>,
    /// Exact `<…>` span of the type-argument list written on a classifier reference's own (last)
    /// segment, keyed by that reference's type span. Diagnostics about the written arguments report
    /// at the list itself, which the reference's span does not cover.
    pub type_argument_list_spans: crate::fx_hash::HashMap<Span, Span>,
    /// Every `typealias Name<T…> = Target`: the alias name, its declared type-parameter names, and
    /// the complete source target shape. Resolution binds this once for semantic use and metadata.
    pub type_alias_fun: Vec<(String, Vec<String>, TypeRef)>,
    /// File-scope type-alias declarations with their complete syntax and exact declaration spans.
    /// The parallel semantic tables above are retained for existing consumers.
    pub type_alias_decls: Vec<TypeAliasDecl>,
    /// File-level annotations (`@file:Foo(args…)`) with their complete unresolved reference and
    /// argument expressions. Resolution binds the reference span to a semantic classifier identity;
    /// plugins may still use the retained spelling for source-oriented configuration.
    pub file_annotations: Vec<(AnnotationRef, Vec<ExprId>)>,
    /// Call arguments written with the spread operator (`*arr`), keyed by the inner expression (the
    /// `arr` that appears in the call's `args`) and mapped to the span of the `*`. Lets the vararg
    /// lowering pass the array through (`Arrays.copyOf`) instead of packing it as one element.
    pub spread_arg_stars: crate::fx_hash::HashMap<u32, Span>,
    /// Annotations written on a TYPE (`@Composable () -> Unit`, `@UnsafeVariance T`), keyed by the
    /// type's start offset (`TypeRef.span.lo`). The parser consumes leading `@Foo` before a type and
    /// records the simple names here; a plugin recovers them via the type's span (e.g. to detect a
    /// composable function type) without bloating every `TypeRef`. Absent ⇒ the type had no annotations.
    /// Annotation references applied to a type, keyed by the annotated type's start offset. Each
    /// reference retains its complete source spelling and own span until name resolution commits it
    /// to a canonical classifier identity.
    pub type_annotations: crate::fx_hash::HashMap<u32, Vec<AnnotationRef>>,
    /// Argument expressions of the type-use annotations in [`Self::type_annotations`] written with
    /// a non-empty argument list, keyed by the annotation reference's span.
    pub type_annotation_arguments: crate::fx_hash::HashMap<(u32, u32), Vec<ExprId>>,
    /// Names written on function-type parameters (`(count: Int) -> Unit`), keyed by the parameter
    /// type's start offset like [`Self::type_annotations`]. `@Metadata` records each as a
    /// `@ParameterName` annotation on that parameter's type.
    pub function_type_parameter_names: crate::fx_hash::HashMap<u32, String>,
    /// Declaration type parameters carrying annotations, keyed by the exact start of their owning
    /// declaration's signature and then kept in source order. This is distinct from
    /// [`Self::type_annotations`]: `class C<@Ann T>` annotates the declaration of `T`, not a type use.
    pub declaration_type_parameter_annotations:
        crate::fx_hash::HashMap<u32, Vec<AnnotatedTypeParameter>>,
    /// The declaring type parameter of each upper bound, keyed by the start of the bound's type
    /// reference: `<T : B>` and `where T : B` both map `B` to the parameter as `<…>` wrote it,
    /// annotations and inline bound included, which is where kotlinc reports about the parameter.
    pub type_parameter_bound_owners: crate::fx_hash::HashMap<u32, crate::diag::Span>,
    /// Signature starts for typealiases with declaration type parameters. Typealiases currently live
    /// in the structural alias tables rather than `Decl`; this exact owner set lets semantic annotation
    /// resolution use file scope without guessing from names or source text.
    pub type_alias_declaration_starts: crate::fx_hash::HashSet<u32>,
    /// The `assert(...)` mode `-Xassertions` / `// ASSERTIONS_MODE:` selects, or `None` for the
    /// platform's default (kotlinc's JVM default is `legacy`: an ordinary inline call).
    pub assertions: Option<crate::types::AssertionCompilation>,
    /// `+ExplicitContextArguments`: named context parameters may be supplied at a call site instead
    /// of being selected from the implicit receiver and lexical scope.
    pub explicit_context_arguments: bool,
    /// `+ContextSensitiveResolutionUsingExpectedType`: an otherwise-unbound simple classifier or
    /// classifier value may be selected from the expected type's nested classifier hierarchy.
    pub context_sensitive_resolution_using_expected_type: bool,
    /// `+AllowAccessToProtectedFieldFromSuperCompanion`: a protected `const` or `@JvmField`
    /// property of a superclass's companion is a static field of the superclass, which a subclass
    /// may use. Without it only a `@JvmStatic` member is exposed.
    pub protected_super_companion_fields_exposed: bool,
    /// `+BareArrayClassLiteral`: permit builtin `Array` without explicit type arguments on the
    /// left of `::class`; semantic resolution supplies its star projection.
    pub bare_array_class_literal: bool,
    /// `+ForbidArrayOfNothingInLhsOfClassLiteral`: a class literal of `Array<Nothing>` or
    /// `Array<Nothing?>` is an error rather than a warning.
    pub forbid_array_of_nothing_in_lhs_of_class_literal: bool,
    /// `+EnumEntries`: expose the synthetic classifier property `E.entries` on enum classes.
    pub enum_entries_enabled: bool,
    /// `+CollectionLiterals`: uses of `kotlin.ExperimentalCollectionLiteralsApi` declarations are
    /// accepted without an opt-in, as kotlinc's opt-in usage check does.
    pub collection_literals_enabled: bool,
    /// `+PrioritizedEnumEntries`: the synthetic enum property wins over a same-named companion
    /// declaration. With the legacy feature disabled, the companion rung is considered first.
    pub prioritized_enum_entries: bool,
    /// Whether signed integer constant expressions may adapt to unsigned parameters explicitly
    /// marked with `kotlin.internal.ImplicitIntegerCoercion`.
    pub implicit_signed_to_unsigned_integer_conversion: bool,
    /// `+DataClassCopyRespectsConstructorVisibility` (`-Xconsistent-data-class-copy-visibility`):
    /// a data class's synthesized `copy`/`copy$default` take the primary constructor's visibility
    /// instead of being unconditionally public. Signature collection combines it with the per-class
    /// `kotlin.ConsistentCopyVisibility` / `kotlin.ExposedCopyVisibility` annotations.
    pub data_copy_respects_ctor_visibility: bool,
    /// Configured property-parameter annotation defaulting, projected once from language features.
    pub property_annotation_default_target_mode: crate::types::PropertyAnnotationDefaultTargetMode,
    /// What this file's compilation reproduces of kotlinc, projected from its language features so
    /// every later phase reads it from the file instead of a process setting.
    pub reference: crate::kotlin_version::ReferenceProfile,
    /// `+UnitConversionsOnArbitraryExpressions`: a call argument whose function value returns
    /// non-`Unit` may be converted to a function type returning `Unit`.
    pub unit_conversions_on_arbitrary_expressions: bool,
    /// `+EagerLambdaAnalysis`: a lambda that does not discriminate applicable candidates by its
    /// shape is analyzed before the most specific candidate is chosen.
    pub eager_lambda_analysis: bool,
    /// `+AllowEagerSupertypeAccessibilityChecks`: a missing supertype found at a constructor call
    /// (or behind a dispatch receiver already reported) is an error rather than a warning.
    pub allow_eager_supertype_accessibility_checks: bool,
    /// Before Kotlin language level 2.4, a lambda implementation keeps the body's inferred result
    /// separately from the caller-facing function result. The checked FIR boundary records that
    /// semantic choice so a backend never needs its own language-version switch.
    pub lambda_implementation_uses_inferred_result: bool,
    /// `+FullValueClasses` (boxed value classes with structural members) is enabled when this
    /// is `None`; otherwise it is the `UNSUPPORTED_FEATURE` such a declaration reports.
    pub unsupported_full_value_classes: Option<crate::diag::NamedMessage>,
    /// `+AllowSmartCastsOnValueClassUnderlyingProperties`: a value class's component declared in
    /// another module is a stable smart-cast subject.
    pub smart_cast_value_class_components: bool,
    /// `+ForbidValueClassRecursionViaTypeParameters`: a value class whose underlying type reaches
    /// itself through a type parameter's bound is an error rather than a deprecation warning.
    pub forbid_value_class_recursion_via_type_parameters: bool,
    /// The exact deprecation message selected by this compilation's reference release. Releases
    /// before the warning/error split leave this absent and report the construct as a plain error.
    pub value_class_recursion_via_type_parameters_warning: Option<String>,
    /// Declaration-use deprecation migrations selected at the language-feature boundary.
    pub deprecation_migrations: crate::features::DeprecationMigrations,
    /// `+ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects`: a non-overriding `operator fun
    /// equals` in an enum entry or anonymous object is an error rather than a deprecation warning.
    pub forbid_operator_equals_in_enum_entries_and_anonymous_objects: bool,
    /// `CheckOptInOnPureEnumEntries`: an enum entry without a written constructor call reports the
    /// opt-in requirement of the constructor it selects as an error rather than a warning.
    pub check_opt_in_on_pure_enum_entries: bool,
    /// Exact per-compilation warning text for that transition. Releases before the diagnostic split
    /// leave this absent and report the construct as an ordinary error.
    pub inapplicable_operator_modifier_warning: Option<String>,
    /// `+NormalizeNaNValuesInConstContext`: every NaN a compile-time constant evaluates to is the
    /// canonical NaN of its type, whatever sign and payload the arithmetic produced.
    pub normalize_nan_in_const_context: bool,
    /// `+IntrinsicConstEvaluation`: a constant context (an annotation argument, a `const val`)
    /// also evaluates the intrinsic-const reads it otherwise rejects, such as an entry's `name`.
    pub intrinsic_const_evaluation: bool,
    /// The return value checker mode in effect (`-Xreturn-value-checker`, else the language
    /// version's default).
    pub return_value_checker: crate::features::ReturnValueCheckerMode,
    /// `+ReturnValueCheckerIsStable`: the ignorability annotations are accepted whatever the
    /// checker mode, as the checker is no longer experimental.
    pub return_value_checker_is_stable: bool,
    /// `+CustomEqualsInValueClasses`: permit the typed `equals(Self)` convention in a value class
    /// whose selected representation is inline rather than full/boxed.
    pub custom_equals_in_value_classes: bool,
    /// `+ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds`: the outermost application of
    /// a type operator's target and of a callable's type-parameter bound is bound-checked too.
    pub forbid_upper_bounds_violation_on_type_operator_and_parameter_bounds: bool,
    /// `+ForbidUselessTypeArgumentsIn25`: type arguments that select nothing (on a qualifier reaching
    /// a static member, …) are errors rather than deprecation warnings.
    pub forbid_useless_type_arguments: bool,
    /// Release-owned warning formatting for class-literal diagnostics whose declaration-specific
    /// leading message is known only after classifier selection.
    pub useless_type_arguments_warning_format: Option<crate::features::DeprecationWarningFormat>,
    /// `+ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier`: an annotated or
    /// type-argument segment cannot name a package, and a parenthesized package qualifier is an
    /// error rather than a deprecation warning.
    pub forbid_package_qualifier_forms: bool,
    /// Exact warning text for a parenthesized package qualifier before that transition; `None` for
    /// a release without it.
    pub parenthesized_package_qualifier_warning: Option<String>,
    /// Exact warning text for type arguments on an earlier package segment before that
    /// transition; `None` for a release without it.
    pub package_qualifier_type_arguments_warning: Option<String>,
    /// Exact per-compilation warning text for the useless-type-argument transition.
    pub type_arguments_not_allowed_warning: Option<String>,
    /// Exact warning text when the same transition applies to a standalone singleton value.
    pub explicit_type_arguments_in_property_access_warning: Option<String>,
    /// `+ErrorAboutDataClassCopyVisibilityChange`: a `data class` whose generated `copy()` exposes its
    /// non-public primary constructor, and a use of that `copy()`, are errors rather than warnings.
    pub error_about_data_class_copy_visibility_change: bool,
    /// Exact per-compilation deprecation text for the non-public-constructor declaration warning.
    pub data_class_copy_visibility_change_warning: Option<String>,
    /// Exact per-compilation deprecation text for an inaccessible generated `copy()` usage warning.
    pub data_class_invisible_copy_usage_warning: Option<String>,
    /// `+ReportTypeVarianceConflictsInDnnAndFlexible`: the class variance checker also walks a
    /// definitely-non-null type and a flexible (platform) type. Without it those types are skipped.
    pub report_type_variance_conflicts_in_dnn_and_flexible: bool,
    /// The language features deciding which reified type arguments are reported, and how.
    pub reified_type_arguments: crate::features::ReifiedTypeArgumentFeatures,
    /// `+JvmSupportRecursiveTypeOf`: permit reflective descriptions of non-reified type
    /// parameters whose declared upper bounds contain a cycle.
    pub recursive_type_of: bool,
    /// Opt-in markers accepted module-wide (`-opt-in`), as dotted fully qualified names.
    pub opted_in_markers: Vec<String>,
}

impl File {
    /// Release body arenas while retaining declaration metadata.
    pub fn release_body_arenas(&mut self) {
        let mut retained_expr_spans = crate::fx_hash::HashMap::default();
        for declaration in &self.decl_arena {
            match declaration {
                Decl::Fun(function) => retain_param_default_spans(
                    &function.params,
                    &self.expr_spans,
                    &mut retained_expr_spans,
                ),
                Decl::Class(class) => {
                    retain_class_default_spans(class, &self.expr_spans, &mut retained_expr_spans)
                }
                Decl::Property(_) => {}
            }
        }
        self.retained_expr_spans = retained_expr_spans;
        self.expr_arena = Vec::new();
        self.stmt_arena = Vec::new();
        self.expr_spans = Vec::new();
        self.stmt_spans = Vec::new();
        self.forget_span_index();
        self.expr_lines = Vec::new();
        self.expr_source_lines = Vec::new();
        self.expr_end_lines = Vec::new();
        self.stmt_lines = Vec::new();
        self.assignment_target_lines = Default::default();
        self.deferred_val_declarations = Default::default();
        self.value_operator_spans = Default::default();
        self.when_subject_variables = Default::default();
        // Both return-label span tables are keyed by the arenas released here.
        self.return_label_spans.clear();
        self.assignment_target_spans = Default::default();
        self.assignment_overload_calls = Default::default();
        self.compound_assignment_read_spans = Default::default();
        self.init_blocks = Default::default();
        self.incdec_accesses = Default::default();
        self.call_arg_names = Default::default();
        self.collection_literal_calls = Default::default();
        self.call_arg_name_spans = Default::default();
        self.empty_call_open_paren_spans = Default::default();
        self.exact_member_name_spans = Default::default();
        self.operator_token_spans = Default::default();
        self.binary_reference_tokens = Default::default();
        self.nullable_callable_ref_receivers = Default::default();
        self.class_literal_references = Default::default();
        self.non_adjacent_member_dot_spans = Default::default();
        self.call_has_trailing_lambda = Default::default();
        self.trailing_call_close_paren_ends = Default::default();
        self.infix_calls = Default::default();
        self.call_type_args = Default::default();
        self.parenthesized_expression_spans = Default::default();
        self.annotation_type_references = Default::default();
        self.standalone_type_argument_qualifiers = Default::default();
        self.anonymous_object_classes = Default::default();
        self.anonymous_object_enclosing_functions = Default::default();
        self.local_class_name_provenance = Default::default();
        self.suspend_continuation_ordinals = Default::default();
        self.local_class_decls = Default::default();
        self.local_class_enclosing_declarations = Default::default();
        self.local_class_lexical_classifier_owners = Default::default();
        self.local_class_nested = Default::default();
        self.hoisted_classifier_source_names = Default::default();
        self.hoisted_classifier_owners = Default::default();
        self.lambda_param_types = Default::default();
        self.lambda_param_spans = Default::default();
        self.lambda_parameter_roles = Default::default();
        self.lambda_explicit_arrows = Default::default();
        self.anon_fun_lambdas = Default::default();
        self.anon_fun_context_count = Default::default();
        self.callable_reference_provenance = Default::default();
        self.generated_class_sequence_starts = Default::default();
        self.lambda_lifting_sites = Default::default();
        self.local_function_lifting_sites = Default::default();
        self.local_delegates = Default::default();
        self.anon_fun_receivers = Default::default();
        self.suspend_lambdas = Default::default();
        self.unescaped_underscore_names = Default::default();
        self.lambda_labels = Default::default();
        self.lambda_call_labels = Default::default();
        self.destructuring = Default::default();
        self.base_arg_names = Default::default();
        self.anon_fun_ret = Default::default();
        self.file_annotations = Default::default();
        self.spread_arg_stars = Default::default();
    }

    pub fn expr_span(&self, id: ExprId) -> Option<Span> {
        self.expr_spans
            .get(id.0 as usize)
            .copied()
            .or_else(|| self.retained_expr_spans.get(&id).copied())
    }

    /// The span of the name the member access `member` (`receiver.name`, or a safe call
    /// `receiver?.name(...)`) selects: recorded where the expression's end cannot locate it,
    /// otherwise its last `name.len()` bytes.
    pub fn member_name_span(&self, member: ExprId, name: &str) -> Span {
        if let Some(span) = self.exact_member_name_spans.get(&member.0) {
            return *span;
        }
        let span = self.expr_spans[member.0 as usize];
        Span::new(span.hi.saturating_sub(name.len() as u32), span.hi)
    }

    pub fn is_local_declaration(&self, id: DeclId) -> bool {
        self.local_declarations.contains(&id)
    }

    pub(crate) fn mark_local_declaration(&mut self, id: DeclId) {
        self.local_declarations.insert(id);
    }

    /// Whether call argument `id` (the inner expr of `*expr`) was written with the spread operator.
    pub fn is_spread_arg(&self, id: ExprId) -> bool {
        self.spread_star_span(id).is_some()
    }

    /// The span of the `*` that makes call argument `id` a spread, when it is one.
    pub fn spread_star_span(&self, id: ExprId) -> Option<Span> {
        self.spread_arg_stars.get(&id.0).copied()
    }

    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.expr_arena[id.0 as usize]
    }

    pub fn stmt(&self, id: StmtId) -> &Stmt {
        &self.stmt_arena[id.0 as usize]
    }
    pub fn decl(&self, id: DeclId) -> &Decl {
        &self.decl_arena[id.0 as usize]
    }

    pub fn decl_mut(&mut self, id: DeclId) -> &mut Decl {
        &mut self.decl_arena[id.0 as usize]
    }

    pub fn add_expr(&mut self, e: Expr, span: Span) -> ExprId {
        let id = ExprId(self.expr_arena.len() as u32);
        self.expr_arena.push(e);
        self.expr_spans.push(span);
        id
    }
    pub fn add_stmt(&mut self, s: Stmt, span: Span) -> StmtId {
        let id = StmtId(self.stmt_arena.len() as u32);
        self.stmt_arena.push(s);
        self.stmt_spans.push(span);
        id
    }
    pub fn add_decl(&mut self, d: Decl) -> DeclId {
        let id = DeclId(self.decl_arena.len() as u32);
        self.decl_arena.push(d);
        id
    }

    pub(crate) fn add_hoisted_classifier(
        &mut self,
        mut classifier: ClassDecl,
        owner: &str,
        position: usize,
    ) -> DeclId {
        let source_name = std::mem::take(&mut classifier.name);
        classifier.name = format!("{owner}.{source_name}");
        let id = self.add_decl(Decl::Class(classifier));
        self.decls.insert(position, id);
        self.hoisted_classifier_source_names.insert(id, source_name);
        self.adopt_hoisted_classifiers(id, position + 1);
        id
    }

    /// Evaluate the narrow AST-only string-constant language shared by lowering and native plugins.
    ///
    /// Keeping this traversal on [`File`] gives both consumers one definition of which syntax is
    /// accepted: string literals, `Char` literals that have a Unicode-scalar spelling, templates made
    /// entirely from accepted parts, and top-level property references whose initializer is accepted.
    /// This is deliberately not a general Kotlin constant evaluator; unsupported syntax returns
    /// `None`, and each caller owns its own fallback or diagnostic policy.
    ///
    /// The result is a [`KtString`], not a Rust `String`: a `Char` part may be a UTF-16 code unit
    /// with no Unicode-scalar form (`'\uD800'`), and a string literal may already carry one, so the
    /// value can only be spelled as code units. Recursion through property references is bounded so
    /// malformed or cyclic input cannot overflow the compiler stack.
    /// Whether `declaration` is the synthetic class structurally owned by an anonymous-object
    /// construction in this file.
    ///
    /// Consumers must use declaration identity rather than inspecting the parser's generated class
    /// name. The name is an emission detail and may contain source-derived or sequence text; this map
    /// is the AST's canonical ownership relation and cannot confuse an ordinary user class that happens
    /// to resemble a synthetic naming convention.
    pub fn is_anonymous_object_class(&self, declaration: DeclId) -> bool {
        self.anonymous_object_classes
            .values()
            .any(|candidate| *candidate == declaration)
    }

    /// Whether the predicate accepts any expression root structurally owned by `declaration`.
    ///
    /// This is the declaration-level counterpart to [`Self::any_child_expr`]: it is the single
    /// inventory of expression-bearing declaration fields. Callers decide how (or whether) to walk
    /// below each returned root, so capture analysis, source tooling, and future structural queries
    /// do not each grow their own class/function/property field list as the AST evolves.
    ///
    /// Nested member declarations are included. A local class stored in a statement is deliberately
    /// not descended here: parser normalization also hoists that class into `File::decls`, where it
    /// is visited as an isolated declaration just like the semantic checker visits it. No evaluation
    /// order is promised; this method describes containment only and may short-circuit.
    pub fn any_decl_expr(
        &self,
        declaration: DeclId,
        predicate: &mut impl FnMut(ExprId) -> bool,
    ) -> bool {
        match self.decl(declaration) {
            Decl::Fun(function) => any_fun_decl_expr(function, predicate),
            Decl::Class(class) => any_class_decl_expr(class, predicate),
            Decl::Property(property) => any_property_decl_expr(property, predicate),
        }
    }

    /// Whether the predicate accepts any expression root structurally owned by `function`.
    ///
    /// This narrower companion to [`Self::any_decl_expr`] deliberately reuses the same generic
    /// function inventory. Passes that need function-level ownership (rather than only top-level
    /// declaration ownership) therefore include parameter defaults and annotation arguments as
    /// well as the body without recreating that field list in resolver-specific code.
    pub fn any_fun_expr(
        &self,
        function: &FunDecl,
        predicate: &mut impl FnMut(ExprId) -> bool,
    ) -> bool {
        any_fun_decl_expr(function, predicate)
    }

    /// Whether any *direct* child expression or child statement of `e` satisfies the given predicate
    /// — the single structural definition of "what an expression contains", with `||`/`.any()`
    /// short-circuiting. Tree walks (free-variable / capture / `try` / `break`-context checks)
    /// delegate their uniform recursion here, overriding only the variants whose handling differs
    /// (scope boundaries, leaf checks); a new `Expr` variant is then covered by adding one arm
    /// *here*, not in every walker.
    pub fn any_child_expr(
        &self,
        e: ExprId,
        fe: &mut impl FnMut(ExprId) -> bool,
        fs: &mut impl FnMut(StmtId) -> bool,
    ) -> bool {
        match self.expr(e) {
            Expr::IntLit(_)
            | Expr::LongLit(_)
            | Expr::UIntLit(_)
            | Expr::ULongLit(_)
            | Expr::DoubleLit(_)
            | Expr::FloatLit(_)
            | Expr::BoolLit(_)
            | Expr::StringLit(_)
            | Expr::CharLit(_)
            | Expr::NullLit
            | Expr::Break { .. }
            | Expr::Continue { .. }
            | Expr::UnsupportedAnnotationArgument(_)
            | Expr::Name(_) => false,
            Expr::AnnotationArrayLiteral(elements) => elements.iter().any(|&element| fe(element)),
            Expr::CallableRef { receiver, .. } => receiver.is_some_and(&mut *fe),
            Expr::Return { value, .. } => match value {
                Some(v) => fe(*v),
                None => false,
            },
            Expr::NotNull { operand }
            | Expr::Throw { operand }
            | Expr::Unary { operand, .. }
            | Expr::Is { operand, .. }
            | Expr::As { operand, .. }
            | Expr::Lambda { body: operand, .. } => fe(*operand),
            Expr::Elvis { lhs, rhs } | Expr::Binary { lhs, rhs, .. } => fe(*lhs) || fe(*rhs),
            Expr::RangeTo { lo, hi, .. } => fe(*lo) || fe(*hi),
            Expr::IncDec { target, .. } => fe(*target),
            Expr::InRange {
                value, start, end, ..
            } => fe(*value) || fe(*start) || fe(*end),
            Expr::Member { receiver, .. } => fe(*receiver),
            Expr::ExtensionAccess { receiver, callable } => fe(*receiver) || fe(*callable),
            Expr::Index { array, indices } => fe(*array) || indices.iter().any(|&i| fe(i)),
            Expr::SafeIndex {
                receiver,
                access,
                element,
                indices,
            }
            | Expr::SafeIndexIncDec {
                receiver,
                access,
                element,
                indices,
                ..
            } => {
                fe(*receiver)
                    || fe(*access)
                    || fe(*element)
                    || indices.iter().any(|&index| fe(index))
            }
            Expr::Call { callee, args } => fe(*callee) || args.iter().any(|&a| fe(a)),
            Expr::SafeCall { receiver, args, .. } => {
                fe(*receiver) || args.as_ref().is_some_and(|a| a.iter().any(|&x| fe(x)))
            }
            Expr::Template(parts) => parts
                .iter()
                .any(|p| matches!(p, TemplatePart::Expr(x) if fe(*x))),
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => fe(*cond) || fe(*then_branch) || else_branch.is_some_and(&mut *fe),
            Expr::Block { stmts, trailing } => {
                stmts.iter().any(|&s| fs(s)) || trailing.is_some_and(&mut *fe)
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => fe(*body) || catches.iter().any(|c| fe(c.body)) || finally.is_some_and(&mut *fe),
            Expr::When { subject, arms } => {
                subject.is_some_and(&mut *fe)
                    || arms.iter().any(|a| {
                        a.conditions.iter().any(|c| fe(c.expression()))
                            || a.guard.is_some_and(&mut *fe)
                            || fe(a.body)
                    })
            }
        }
    }

    /// Whether any direct child expression of statement `s` satisfies the predicate. (A statement
    /// never directly contains another statement — nesting goes through a `Block` expression, handled
    /// by [`any_child_expr`](Self::any_child_expr).) Companion to that method.
    pub fn any_child_stmt(&self, s: StmtId, fe: &mut impl FnMut(ExprId) -> bool) -> bool {
        match self.stmt(s) {
            Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Return(None, _)
            | Stmt::IncDec { .. }
            | Stmt::LocalLateinit { .. } => false,
            Stmt::Local { init, .. }
            | Stmt::Destructure { init, .. }
            | Stmt::Assign { value: init, .. }
            | Stmt::LocalDelegate { delegate: init, .. }
            | Stmt::Return(Some(init), _)
            | Stmt::Expr(init) => fe(*init),
            Stmt::AssignMember {
                receiver, value, ..
            } => fe(*receiver) || fe(*value),
            Stmt::AssignIndex {
                array,
                indices,
                value,
            } => fe(*array) || indices.iter().any(|&i| fe(i)) || fe(*value),
            Stmt::AssignSafeIndex {
                receiver,
                access,
                element,
                indices,
                value,
            } => {
                fe(*receiver)
                    || fe(*access)
                    || fe(*element)
                    || indices.iter().any(|&index| fe(index))
                    || fe(*value)
            }
            Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
                fe(*cond) || fe(*body)
            }
            Stmt::For { range, body, .. } => fe(range.start) || fe(range.end) || fe(*body),
            Stmt::ForEach { iterable, body, .. } => fe(*iterable) || fe(*body),
            Stmt::LocalFun(f) => matches!(&f.body, FunBody::Expr(b) | FunBody::Block(b) if fe(*b)),
            // A local class's members are hoisted + walked separately; it has no inline child expr here.
            Stmt::LocalClass(_) | Stmt::LocalTypeAlias(_) => false,
            Stmt::CompoundAssign { target, value, .. } => fe(*target) || fe(*value),
        }
    }

    pub fn expr_uses_any_name(&self, e: ExprId, names: &crate::fx_hash::HashSet<&str>) -> bool {
        expr_refs_name(self, e, names)
    }

    pub fn expr_uses_name_deep(&self, e: ExprId, name: &str) -> bool {
        let names: crate::fx_hash::HashSet<&str> = std::iter::once(name).collect();
        expr_refs_name_inner(self, e, &names, true)
    }

    pub fn expr_uses_any_name_deep(
        &self,
        e: ExprId,
        names: &crate::fx_hash::HashSet<&str>,
    ) -> bool {
        expr_refs_name_inner(self, e, names, true)
    }
}

fn expr_refs_name(file: &File, e: ExprId, names: &crate::fx_hash::HashSet<&str>) -> bool {
    expr_refs_name_inner(file, e, names, false)
}

fn stmt_refs_name(
    file: &File,
    s: StmtId,
    names: &crate::fx_hash::HashSet<&str>,
    into_lambdas: bool,
) -> bool {
    match file.stmt(s) {
        Stmt::IncDec { name, .. } => names.contains(name.as_str()),
        Stmt::Assign { name, value } => {
            names.contains(name.as_str()) || expr_refs_name_inner(file, *value, names, into_lambdas)
        }
        Stmt::LocalFun(function) if into_lambdas => {
            let mut shadowed = function
                .params
                .iter()
                .map(|parameter| parameter.name.as_str())
                .collect::<crate::fx_hash::HashSet<_>>();
            shadowed.insert(function.name.as_str());
            let remaining = names
                .difference(&shadowed)
                .copied()
                .collect::<crate::fx_hash::HashSet<_>>();
            !remaining.is_empty()
                && matches!(
                    &function.body,
                    FunBody::Expr(body) | FunBody::Block(body)
                        if expr_refs_name_inner(file, *body, &remaining, true)
                )
        }
        Stmt::LocalFun(_) => false,
        _ => file.any_child_stmt(s, &mut |c| {
            expr_refs_name_inner(file, c, names, into_lambdas)
        }),
    }
}

fn expr_refs_name_inner(
    file: &File,
    e: ExprId,
    names: &crate::fx_hash::HashSet<&str>,
    into_lambdas: bool,
) -> bool {
    match file.expr(e) {
        Expr::Name(n) => names.contains(n.as_str()),
        Expr::Lambda { params, body } if into_lambdas => {
            let mut shadowed: crate::fx_hash::HashSet<&str> =
                params.iter().map(String::as_str).collect();
            if params.is_empty() {
                shadowed.insert("it");
            }
            let remaining: crate::fx_hash::HashSet<&str> =
                names.difference(&shadowed).copied().collect();
            !remaining.is_empty() && expr_refs_name_inner(file, *body, &remaining, true)
        }
        Expr::Lambda { .. } => false,
        _ => file.any_child_expr(
            e,
            &mut |c| expr_refs_name_inner(file, c, names, into_lambdas),
            &mut |s| stmt_refs_name(file, s, names, into_lambdas),
        ),
    }
}

// ---- S-expression debug printer (used by parser tests) ---------------------------------------

impl File {
    pub fn debug_tree(&self) -> String {
        let mut s = String::new();
        for &d in &self.decls {
            self.write_decl(d, &mut s);
            s.push('\n');
        }
        s
    }

    fn write_decl(&self, id: DeclId, out: &mut String) {
        match self.decl(id) {
            Decl::Property(p) => {
                out.push_str(&format!(
                    "({} {}",
                    if p.is_var { "var" } else { "val" },
                    p.name
                ));
                if let Some(t) = &p.ty {
                    out.push_str(&format!(" :{}", t.name));
                }
                out.push(' ');
                match p.init {
                    Some(i) => self.write_expr(i, out),
                    None => out.push_str("<lateinit>"),
                }
                out.push(')');
            }
            Decl::Class(c) if c.is_interface() => {
                out.push_str(&format!("(interface {}", c.name));
                for m in &c.methods {
                    out.push_str(&format!(" (absfun {})", m.name));
                }
                out.push(')');
            }
            Decl::Class(c) if c.is_enum() => {
                out.push_str(&format!("(enum {}", c.name));
                for e in &c.enum_entries {
                    out.push_str(&format!(" {}", e.name));
                }
                out.push(')');
            }
            Decl::Class(c) => {
                let keyword = match (c.singleton, c.kind) {
                    (true, _) => "object",
                    (_, ClassKind::Annotation) => "annotation",
                    _ => "class",
                };
                out.push_str(&format!("({} {}", keyword, c.name));
                for p in &c.props {
                    out.push_str(&format!(
                        " ({} {} {})",
                        if p.is_var { "var" } else { "val" },
                        p.name,
                        p.ty.name
                    ));
                }
                for m in &c.methods {
                    out.push(' ');
                    let id = DeclId(u32::MAX); // not arena-backed; render inline
                    let _ = id;
                    out.push_str(&format!("(method {}", m.name));
                    for p in &m.params {
                        out.push_str(&format!(" (param {} {})", p.name, p.ty.name));
                    }
                    if let Some(r) = &m.ret {
                        out.push_str(&format!(" :{}", r.name));
                    }
                    out.push(')');
                }
                out.push(')');
            }
            Decl::Fun(f) => {
                out.push_str(&format!("(fun {}", f.name));
                for p in &f.params {
                    out.push_str(&format!(" (param {} {})", p.name, p.ty.name));
                }
                if let Some(r) = &f.ret {
                    out.push_str(&format!(" :{}", r.name));
                }
                out.push(' ');
                match &f.body {
                    FunBody::Expr(e) | FunBody::Block(e) => self.write_expr(*e, out),
                    FunBody::None => out.push_str("<none>"),
                }
                out.push(')');
            }
        }
    }

    fn write_member_name(&self, access: ExprId, out: &mut String) {
        if let Expr::Member { name, .. } = self.expr(access) {
            out.push(' ');
            out.push_str(name);
        }
    }

    fn write_safe_index(
        &self,
        out: &mut String,
        label: &str,
        receiver: ExprId,
        access: ExprId,
        indices: &[ExprId],
    ) {
        out.push_str(label);
        self.write_expr(receiver, out);
        self.write_member_name(access, out);
        for &index in indices {
            out.push(' ');
            self.write_expr(index, out);
        }
        out.push(')');
    }

    fn write_expr(&self, id: ExprId, out: &mut String) {
        match self.expr(id) {
            Expr::IntLit(v) => out.push_str(&v.to_string()),
            Expr::LongLit(v) => out.push_str(&format!("{v}L")),
            Expr::UIntLit(v) => out.push_str(&format!("{v}u")),
            Expr::ULongLit(v) => out.push_str(&format!("{v}uL")),
            Expr::DoubleLit(v) => out.push_str(&format!("{v}d")),
            Expr::FloatLit(v) => out.push_str(&format!("{v}f")),
            Expr::BoolLit(b) => out.push_str(if *b { "true" } else { "false" }),
            Expr::StringLit(s) => out.push_str(&format!("{s:?}")),
            // A code unit that is not a scalar value (a lone surrogate) has no `char` to print.
            Expr::CharLit(c) => match char::from_u32(*c as u32) {
                Some(c) => out.push_str(&format!("'{c}'")),
                None => out.push_str(&format!("'\\u{c:04X}'")),
            },
            Expr::NullLit => out.push_str("null"),
            Expr::AnnotationArrayLiteral(elements) => {
                out.push('[');
                for (index, element) in elements.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr(*element, out);
                }
                out.push(']');
            }
            Expr::UnsupportedAnnotationArgument(kind) => {
                out.push_str(match kind {
                    UnsupportedAnnotationArgument::NestedAnnotation => {
                        "<unsupported nested annotation>"
                    }
                });
            }
            Expr::Name(n) => out.push_str(n),
            Expr::NotNull { operand } => {
                out.push_str("(!! ");
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Elvis { lhs, rhs } => {
                out.push_str("(?: ");
                self.write_expr(*lhs, out);
                out.push(' ');
                self.write_expr(*rhs, out);
                out.push(')');
            }
            Expr::Throw { operand } => {
                out.push_str("(throw ");
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Break { label } => {
                out.push_str("(break");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                out.push(')');
            }
            Expr::Continue { label } => {
                out.push_str("(continue");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                out.push(')');
            }
            Expr::Return { value, label } => {
                out.push_str("(return");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                if let Some(v) = value {
                    out.push(' ');
                    self.write_expr(*v, out);
                }
                out.push(')');
            }
            Expr::Lambda { params, body } => {
                out.push_str(&format!(
                    "(lambda {} ",
                    if params.is_empty() {
                        first_lambda_param_or_it(params)
                    } else {
                        params.join(",")
                    }
                ));
                self.write_expr(*body, out);
                out.push(')');
            }
            Expr::Index { array, indices } => {
                out.push_str(if indices.len() == 1 {
                    "(index "
                } else {
                    "(index-multi "
                });
                self.write_expr(*array, out);
                for &i in indices {
                    out.push(' ');
                    self.write_expr(i, out);
                }
                out.push(')');
            }
            Expr::SafeIndex {
                receiver,
                access,
                indices,
                ..
            } => {
                let receiver = *receiver;
                let access = *access;
                let indices = indices.clone();
                self.write_safe_index(out, "(safe-index ", receiver, access, &indices);
            }
            Expr::SafeIndexIncDec {
                receiver,
                access,
                indices,
                prefix,
                ..
            } => {
                let label = if *prefix {
                    "(safe-index-pre "
                } else {
                    "(safe-index-post "
                };
                let receiver = *receiver;
                let access = *access;
                let indices = indices.clone();
                self.write_safe_index(out, label, receiver, access, &indices);
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                out.push_str("(try ");
                self.write_expr(*body, out);
                for c in catches {
                    out.push_str(&format!(" catch {}:{} ", c.name, c.ty.name));
                    self.write_expr(c.body, out);
                }
                if let Some(f) = finally {
                    out.push_str(" finally ");
                    self.write_expr(*f, out);
                }
                out.push(')');
            }
            Expr::Is {
                operand,
                ty,
                negated,
            } => {
                out.push_str(if *negated { "(!is " } else { "(is " });
                self.write_expr(*operand, out);
                out.push_str(&format!(" {})", ty.name));
            }
            Expr::As {
                operand,
                ty,
                nullable,
            } => {
                out.push_str(if *nullable { "(as? " } else { "(as " });
                self.write_expr(*operand, out);
                out.push_str(&format!(" {})", ty.name));
            }
            Expr::InRange {
                value,
                start,
                end,
                kind,
                negated,
            } => {
                out.push_str(if *negated { "(!in " } else { "(in " });
                self.write_expr(*value, out);
                let op = match kind {
                    RangeKind::Through => "..",
                    RangeKind::OpenEnd => "..<",
                    RangeKind::Until => "until",
                    RangeKind::DownTo => "downTo",
                };
                out.push_str(&format!(" {op} "));
                self.write_expr(*start, out);
                out.push(' ');
                self.write_expr(*end, out);
                out.push(')');
            }
            Expr::RangeTo { lo, hi, kind } => {
                let op = match kind {
                    RangeKind::Through => "..",
                    RangeKind::OpenEnd => "..<",
                    RangeKind::Until => "until",
                    RangeKind::DownTo => "downTo",
                };
                out.push_str(&format!("({op} "));
                self.write_expr(*lo, out);
                out.push(' ');
                self.write_expr(*hi, out);
                out.push(')');
            }
            Expr::IncDec {
                target,
                dec,
                prefix,
            } => {
                out.push_str(if *prefix { "(pre" } else { "(post" });
                out.push_str(if *dec { "-- " } else { "++ " });
                self.write_expr(*target, out);
                out.push(')');
            }
            Expr::SafeCall {
                receiver,
                name,
                args,
            } => {
                out.push_str("(?. ");
                self.write_expr(*receiver, out);
                out.push_str(&format!(" {name}"));
                if let Some(args) = args {
                    for a in args {
                        out.push(' ');
                        self.write_expr(*a, out);
                    }
                }
                out.push(')');
            }
            Expr::Template(parts) => {
                out.push_str("(template");
                for p in parts {
                    match p {
                        TemplatePart::Str(s) => out.push_str(&format!(" {s:?}")),
                        TemplatePart::Expr(e) => {
                            out.push(' ');
                            self.write_expr(*e, out);
                        }
                    }
                }
                out.push(')');
            }
            Expr::Unary { op, operand } => {
                out.push_str(&format!("({} ", unop(*op)));
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                out.push_str(&format!("({} ", binop(*op)));
                self.write_expr(*lhs, out);
                out.push(' ');
                self.write_expr(*rhs, out);
                out.push(')');
            }
            Expr::Member { receiver, name } => {
                out.push_str("(. ");
                self.write_expr(*receiver, out);
                out.push_str(&format!(" {name})"));
            }
            Expr::ExtensionAccess { receiver, callable } => {
                out.push_str("(.invoke ");
                self.write_expr(*receiver, out);
                out.push(' ');
                self.write_expr(*callable, out);
                out.push(')');
            }
            Expr::Call { callee, args } => {
                out.push_str("(call ");
                self.write_expr(*callee, out);
                for a in args {
                    out.push(' ');
                    self.write_expr(*a, out);
                }
                out.push(')');
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                out.push_str("(if ");
                self.write_expr(*cond, out);
                out.push(' ');
                self.write_expr(*then_branch, out);
                if let Some(e) = else_branch {
                    out.push(' ');
                    self.write_expr(*e, out);
                }
                out.push(')');
            }
            Expr::When { subject, arms } => {
                out.push_str("(when");
                if let Some(s) = subject {
                    out.push(' ');
                    self.write_expr(*s, out);
                }
                for arm in arms {
                    out.push_str(" (arm");
                    for cnd in &arm.conditions {
                        out.push(' ');
                        self.write_expr(cnd.expression(), out);
                    }
                    if arm.conditions.is_empty() {
                        out.push_str(" else");
                    }
                    if let Some(guard) = arm.guard {
                        out.push_str(" if ");
                        self.write_expr(guard, out);
                    }
                    out.push_str(" => ");
                    self.write_expr(arm.body, out);
                    out.push(')');
                }
                out.push(')');
            }
            Expr::Block { stmts, trailing } => {
                out.push_str("(block");
                for s in stmts {
                    out.push(' ');
                    self.write_stmt(*s, out);
                }
                if let Some(e) = trailing {
                    out.push_str(" =>");
                    self.write_expr(*e, out);
                }
                out.push(')');
            }
            Expr::CallableRef { receiver, name } => {
                if let Some(r) = receiver {
                    self.write_expr(*r, out);
                }
                out.push_str(&format!("::{name}"));
            }
        }
    }
}

#[cfg(test)]
mod tests;
