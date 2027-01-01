//! Checked call targets, intrinsic operations, and selected argument mappings.

use super::{
    CallableId, ExternalCallableId, FirConversion, FirExprId, FirInlineBodyPlan, FirReceiver,
    FirSamConversion, FirTypeSubstitution, FirVarargElement, OriginId, PropertyId, ResolvedTy,
};

/// The final argument-to-parameter decision for one selected call. Source argument order is retained
/// by the surrounding slice; `parameter` is the selected declaration's stable parameter ordinal.
/// A vararg with several source contributions is represented by consecutive `Vararg` entries for
/// the same parameter. This keeps evaluation order explicit without retaining source argument IDs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirCallArgument {
    Expression {
        parameter: u32,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    Default {
        parameter: u32,
        origin: OriginId,
    },
    Vararg {
        parameter: u32,
        origin: OriginId,
        elements: Box<[FirVarargElement]>,
    },
}

/// An intrinsic's selected declaration, as the ordinary call a library keeps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirKeptCall {
    pub target: FirCallTarget,
    pub substitutions: Box<[FirTypeSubstitution]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirIntrinsic {
    /// The exact `kotlin.assert` declaration selected by resolution. Its operands remain lazy until
    /// target realization: a disabled assertion evaluates neither the condition nor its message.
    Assert {
        mode: crate::types::AssertionMode,
    },
    ArrayGet,
    ArraySet,
    StringGet,
    /// `String.plus`, the member or the `String?` extension; `operator` when the source spelled it
    /// `+` rather than calling `plus`.
    StringPlus {
        operator: bool,
        inline_dependency: Option<ExternalCallableId>,
    },
    NullableAnyToString {
        inline_dependency: Option<ExternalCallableId>,
    },
    PrimitiveCompare {
        operand: ResolvedTy,
        /// A comparison of operands whose source types select the direct primitive operator.
        direct_relational: bool,
    },
    CoroutineContext,
    /// The selected stdlib coroutine primitive. Its function block is checked as an ordinary
    /// argument, but common lowering must inline that exact checked block against the current
    /// continuation rather than emit a call to the stdlib declaration's intrinsic-only stub.
    /// `callee` is the selected declaration's source name: the spliced block opens an inline frame
    /// named after it.
    SuspendCoroutineUninterceptedOrReturn {
        callee: Box<str>,
        /// The selected declaration as an ordinary call. A compilation that writes a library keeps
        /// the primitive a call, as kotlinc serializes it, and the program linking the library
        /// realizes it.
        kept_call: Option<Box<FirKeptCall>>,
    },
    UnsignedToString {
        source: ResolvedTy,
    },
    PrimitiveArrayNew {
        element: ResolvedTy,
    },
    /// `enumValueOf<T>(name)` of a reified type parameter, inside the inline function that declares
    /// it, named by inline specialization the same way.
    EnumValueOf {
        classifier: ResolvedTy,
    },
    /// `enumValues<T>()` of a reified type parameter, inside the inline function that declares it.
    /// Inline specialization names the enum; until then `classifier` is that parameter.
    EnumValues {
        classifier: ResolvedTy,
    },
    /// `enumEntries<T>()` of a reified type parameter, inside the inline function that declares
    /// it, named by inline specialization the same way.
    EnumEntries {
        classifier: ResolvedTy,
    },
}

/// Language-defined callable contributed by a classifier. Its identity is the classifier plus this
/// operation, never the source spelling or a platform method descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirClassifierCallable {
    EnumValues,
    /// The classifier's own implicit `valueOf` member — `E.valueOf(name)`.
    EnumValueOf,
    /// The standard library's top-level `enumValueOf<E>(name)`. It resolves to the same lookup as
    /// the member, but it is a different — and `inline` — declaration, so the two stay apart.
    TopLevelEnumValueOf,
    /// The standard library's top-level `enumEntries<E>()`, realized as `E.getEntries()`.
    EnumEntries,
    ArrayConstructor {
        element: ResolvedTy,
    },
    SamConstructor {
        conversion: Box<FirSamConversion>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirCallTarget {
    Module(CallableId),
    External {
        declaration: ExternalCallableId,
        /// Exact singleton receiver selected for this call. This is a checked call-site fact: the
        /// provider's base declaration record predates companion/object selection and therefore
        /// cannot be used to reconstruct it at the backend handoff.
        singleton_dispatch: Option<crate::types::TypeName>,
        /// Exact dependency declaration supplying inherited defaults. The selected implementation
        /// remains `declaration`; this provider is consulted only for checked omitted arguments.
        default_provider: Option<ExternalCallableId>,
        receiver: Option<ResolvedTy>,
        declared_receiver: Option<ResolvedTy>,
        /// A member's dispatch receiver applied as the member's declaring class, when the
        /// receiver's own classifier is a subclass of a generic declaring class: `Base<String>`
        /// for `Derived : Base<String>`. A call binds the declaring class's type parameters from
        /// its arguments. `None` when the receiver already names the declaring class.
        declaring_receiver: Option<ResolvedTy>,
        parameters: Box<[ResolvedTy]>,
        /// Pre-substitution source parameters aligned 1-to-1 with `parameters`, when the provider
        /// recorded them. Includes context parameters and any extension receiver slot at
        /// `extension_receiver_parameter`.
        declared_parameters: Option<Box<[ResolvedTy]>>,
        /// Per-parameter `crossinline`/`noinline` modifiers aligned 1-to-1 with `parameters`
        /// when `inline.can_inline()` (with `None` at `extension_receiver_parameter`), or empty
        /// when not inlineable.
        inline_modifiers: Box<[crate::types::InlineParameterModifier]>,
        result: ResolvedTy,
        declared_result: Option<ResolvedTy>,
        /// The declared results of the declarations a suspend member overrides, nearest first, as
        /// the member hierarchy recorded them on the selected declaration.
        overridden_results: Box<[ResolvedTy]>,
        /// Semantic declaration role inherited through the selected override family. This belongs
        /// to the checked call, not to its provider-owned physical realization: a nearer override
        /// may inherit the role without changing its stable dependency identity.
        semantic_role: Option<crate::types::SemanticCallRole>,
        /// The selected declaration carries `@IntrinsicConstEvaluation`: with constant operands,
        /// its call is a compile-time constant whose operation `semantic_role` names.
        intrinsic_const: bool,
        /// The selected declaration is a numeric step or conversion, recognized from its exact
        /// signature where the call was selected; common lowering folds it on a constant receiver.
        numeric_unary: Option<crate::types::ConstUnaryNumeric>,
        /// Exact identities of the declarations the selected declaration overrides, as the member
        /// hierarchy proved them. Lowering freezes them with the stable dependency identity, so a
        /// target keys a specially implemented language declaration on them, never on the call.
        overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
        suspend: bool,
        inline: crate::libraries::InlineKind,
        inline_plan: Option<Box<FirInlineBodyPlan>>,
        /// Parameter slot occupied by the explicit extension receiver when the selected external
        /// declaration is a member extension. Ordinary members and top-level extensions use `None`.
        extension_receiver_parameter: Option<u32>,
    },
    Intrinsic {
        operation: FirIntrinsic,
        receiver: Option<ResolvedTy>,
        parameters: Box<[ResolvedTy]>,
        result: ResolvedTy,
    },
    Classifier {
        classifier: crate::types::TypeName,
        operation: FirClassifierCallable,
        parameters: Box<[ResolvedTy]>,
        result: ResolvedTy,
    },
    /// A `super`-qualified call: the checker has already picked the exact supertype declaration, so
    /// dispatch is NON-VIRTUAL and no later phase may re-resolve it against the receiver's runtime
    /// class. This is its own target because neither a module nor a dependency callable id can
    /// express "this declaration, bypassing overriding" — the same source declaration is an ordinary
    /// virtual target at every other call site.
    Super {
        /// The original selected qualifier, before a target maps the invocation owner.
        qualifier: crate::types::TypeName,
        owner: crate::types::TypeName,
        /// Classifier whose instance supplies `this` for this selected super dispatch.
        dispatch_owner: crate::types::TypeName,
        /// The selected dispatch instance belongs to an enclosing lexical classifier rather than
        /// the body currently containing the call. Targets such as the JVM must cross that physical
        /// class boundary through an owner-local nonvirtual bridge.
        enclosing_dispatch: bool,
        kind: FirSuperCallKind,
        name: String,
        /// The selected declaration's physical parameters, as its provider published them. They
        /// are parallel to the call's parameters for a source declaration, whose `descriptor` the
        /// target derives from them; a provider-described declaration keeps its own ABI shape.
        parameters: Box<[ResolvedTy]>,
        /// The selected declaration's own semantic parameters, before the call site's
        /// substitution, parallel to the call's arguments: the representation each argument is
        /// passed in. Unset when the provider declares none.
        declared_parameters: Option<Box<[ResolvedTy]>>,
        result: ResolvedTy,
        /// The selected owner is an interface, so the call reaches a default method.
        interface: bool,
        /// Provider-owned realization of the already-selected declaration. This must survive FIR:
        /// a dependency may expose a semantic interface member through a receiver-first static
        /// holder, while a source declaration remains ordinary nonvirtual dispatch until its
        /// target backend chooses an output mode.
        realization: crate::libraries::MemberRealization,
        /// Provider-supplied physical descriptor, if any. A SOURCE declaration leaves it empty, and
        /// the target derives it at realization from the declaration's own, unsubstituted
        /// `parameters` and from `physical_result`. It is not a semantic fact FIR may pin.
        descriptor: String,
        /// The declaration's physical result type, which differs from `result` when the selected
        /// declaration erases or boxes (a generic override, a value class).
        physical_result: ResolvedTy,
        /// The function selected for a super call: a current-module callable, which is also the
        /// exact owner of retained checked defaults, or a dependency callable. An accessor has no
        /// callable of its own and leaves this unset; `kind` names its property. A target realizes
        /// a dependency holder's physical entry from the external case.
        declaration: Option<super::super::ResolvedFunctionOverrideTarget>,
        /// Exact identities of the declarations the selected declaration overrides, as the member
        /// hierarchy proved them. Lowering freezes them with a dependency declaration's identity,
        /// as it does for an ordinary dependency call.
        overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
        source_member: Option<crate::libraries::SourceMember>,
        /// The selected declaration is a `suspend` function: the call is a suspension point, and
        /// a target passes it a continuation.
        suspend: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirSuperCallKind {
    Function,
    /// An accessor of the named current-module property. A dependency property reached through
    /// `super` is a property operation, not a super call.
    PropertyGetter(PropertyId),
    PropertySetter(PropertyId),
}

impl From<CallableId> for FirCallTarget {
    fn from(target: CallableId) -> Self {
        Self::Module(target)
    }
}

impl FirCallTarget {
    pub fn module(&self) -> Option<CallableId> {
        match self {
            Self::Module(target) => Some(*target),
            Self::External { .. }
            | Self::Intrinsic { .. }
            | Self::Classifier { .. }
            | Self::Super { .. } => None,
        }
    }
}

/// A fully selected callable application. There is no name, lookup scope, candidate list, or
/// provider-origin branch left for lowering to interpret.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirCall {
    pub target: FirCallTarget,
    pub dispatch_receiver: Option<FirReceiver>,
    pub extension_receiver: Option<FirReceiver>,
    /// Final call-site-applied semantic value-parameter types, excluding receivers. These are the
    /// slots against which `arguments` were checked. A stable module declaration can still spell
    /// an owner parameter such as `T`; a call through `Box<Int>` records `Int` here so lowering does
    /// not reconstruct class substitutions from the receiver or declaration graph.
    pub parameter_types: Box<[ResolvedTy]>,
    pub arguments: Box<[FirCallArgument]>,
    pub substitutions: Box<[FirTypeSubstitution]>,
    /// The interface-delegation forwarder the call enters, where its class supplies the selected
    /// member by delegation: by dispatch on the receiver, or outright for a `super` target.
    pub delegated_forwarder: Option<super::super::ResolvedDelegatedMemberId>,
    /// Other inherited declarations merged into the selected intersection fake-override slot.
    pub fake_override_siblings: Box<[super::super::ResolvedFunctionOverrideTarget]>,
}
