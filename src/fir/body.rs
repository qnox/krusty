use super::delegate_calls::FirPropertyDelegatePlan;
use super::local_callables::BodyLocalCallableDeclarationId;
use super::local_class_names::FirGeneratedClassProvenance;
use super::local_delegated_properties::{
    FirLocalDelegateDispatchParameter, FirLocalDelegatePlan, LocalDelegateBinding,
    LocalDelegatedPropertyId,
};
use crate::fx_hash::{HashMap, HashSet};

mod annotation_constructions;
mod context_parameters;
mod equality_bound;
pub use annotation_constructions::{FirAnnotationConstruction, FirAnnotationDefaultValue};
pub use equality_bound::FirEqualityBoundGuard;
pub(super) mod value_parameters;
pub use value_parameters::{FirDefaultValue, FirValueParameter, FirVarargParameter};
pub(crate) mod debug_lines;
/// Whether a checked dependency call must, may, or may not be expanded from the callee's body.
pub use crate::libraries::InlineKind;
pub use debug_lines::{FirExpressionDebugLines, FirStatementDebugLines};
mod capture_order;
mod capture_parameters;
pub use capture_parameters::FirCaptureParameter;
mod class_captures;
pub use class_captures::ClassCaptureIdentity;
pub(crate) use class_captures::{
    ClassBodyContext, ClassCaptureBinding, ClassReceiverCaptureSource,
};
mod lifting_sites;
mod local_annotations;
mod local_type_parameters;
pub use lifting_sites::{FirLiftingSite, FirLiftingStep};
pub use local_annotations::FirLocalFunctionAnnotations;
pub use local_type_parameters::FirLocalTypeParameter;
mod origins;
pub use origins::{Origin, OriginStore, SyntheticOriginKind};
mod branches;
pub use branches::{FirCatch, FirWhenBranch, FirWhenCondition, FirWhenSubjectNumericEquality};
mod call_storage;
mod delegated_forwarders;
mod expression_storage;
mod ranges;
pub use ranges::{
    FirIndices, FirProgressionClass, FirProgressionSource, FirRangeCounterKind, FirRangeOperation,
    FirRuntimeConstruction, FirRuntimeFunction,
};
mod indexed_iteration;
pub use indexed_iteration::{FirBuiltinIterableKind, FirIndexedMembers};
mod conversions;
mod source_forms;
mod statements;
pub use statements::*;
mod with_index;
pub use conversions::{FirConversion, FirConversionKind};
pub use source_forms::FirSourceForm;
pub use with_index::{FirIndexedValueComponent, FirWithIndexLoop};
mod callable_dispatch;
pub use callable_dispatch::{
    dispatch_checked_body, CheckedBodySink, ResolvedCallableHeader, ResolvedCallableName,
    ResolvedCallableShape,
};
mod property_access;
pub use property_access::{
    FirClassifierProperty, FirInlineAccessorSplice, FirInlineTypeSubstitution, FirPropertyDispatch,
    FirPropertyReferenceTarget, FirPropertyTarget,
};

use crate::kt_string::KtString;
use crate::types::{Ty, TypeName};

use super::capture::{FirCapture, FirCaptureSource, FirImplicitReceiverCapture};
use super::header::{
    next_id, BodyOwnerId, CallableId, ControlTargetId, DeclarationId, FirCastParameterNamesId,
    FirExprId, FirPlatformNarrowingId, FirSamConversionId, FirStatementId, LocalCallableId,
    LocalValueId, OriginId, PropertyId, SourceFileId, TypeParameterId,
};
use super::identities::ExternalCallableId;
use super::inline_body::FirInlineBodyPlan;
use super::local_class_capture::FirLocalClassCapture;
use super::signature::ResolvedTy;
use super::source_lambda::FirSourceLambda;

/// Exact semantic SAM declaration selected by the ordinary checker. Backend descriptors and holder
/// classes are deliberately absent; the classifier, method declaration shape, and source function
/// shape are sufficient for target realization after overload selection is complete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirSamConversion {
    pub classifier: TypeName,
    pub method: Box<str>,
    /// The abstract method the conversion implements, as the checker selected it.
    pub method_target: FirSamMethod,
    pub parameters: Box<[ResolvedTy]>,
    /// Parameters whose specialization came through a contravariant use-site capture. This is
    /// semantic provenance only; a backend owns any erased adapter representation it requires.
    pub contravariant_parameters: Box<[bool]>,
    pub result: ResolvedTy,
    pub declared_parameters: Box<[ResolvedTy]>,
    pub declared_result: ResolvedTy,
    /// The method as a member of the interface itself (see `SamSignature::interface_params`).
    pub interface_parameters: Box<[ResolvedTy]>,
    pub interface_result: ResolvedTy,
    pub context_count: u32,
    pub has_receiver: bool,
    pub suspend: bool,
    /// The converted value's own callable view is `suspend`. Distinct from [`Self::suspend`], which
    /// is the selected interface method: a non-suspend value adapted to a suspend method keeps its
    /// own `FunctionN`.
    pub source_suspend: bool,
    /// The function-value conversion the value takes before the interface wraps it.
    pub operand: Option<FirSamOperandConversion>,
    /// The selected declaration requires the object-method dispatch path, not an ordinary slot.
    pub requires_object_dispatch: bool,
    /// The converted type applies an intersection type as an argument.
    pub intersection_argument: bool,
    /// The distinct own results of the declarations the selected method overrides, unspecialized.
    pub overridden_results: Box<[ResolvedTy]>,
    pub dispatch_methods: Box<[FirSamMethodFrame]>,
    pub default_methods: Box<[FirSamMethodFrame]>,
    /// A nullable function value converts conditionally: `null` remains `null`; only a non-null
    /// function object is wrapped as the selected SAM classifier.
    pub nullable: bool,
    /// The interface is a Kotlin declaration, not a Java one.
    pub kotlin_interface: bool,
    /// Provider-normalized semantic identities parallel to `declared_parameters`.
    pub parameter_identities: Box<[super::ResolvedParameterIdentity]>,
    /// The interface's own type parameters in declaration order, which the declared shape names.
    pub type_parameters: Box<[FirSamTypeParameter]>,
}

/// A declaration implemented by the conversion, or a default it inherits. Unknown identities
/// remain explicit; no lowering pass may reconstruct one from a method spelling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirSamMethodFrame {
    pub method: Option<FirSamMethod>,
    pub parameters: Box<[ResolvedTy]>,
    pub result: ResolvedTy,
}

/// A function-value conversion applied to the value a SAM conversion wraps, with the fields of
/// [`FirConversionKind::FunctionValue`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirSamOperandConversion {
    pub from: ResolvedTy,
    pub to: ResolvedTy,
    pub ordinal: u32,
    pub keeps_null: bool,
}

/// One type parameter a functional interface declares, with every declared upper bound.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirSamTypeParameter {
    pub name: Box<str>,
    pub bounds: Box<[super::ResolvedTypeParameterBound]>,
}

/// The abstract method a SAM conversion implements.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirSamMethod {
    /// A method a module or a dependency declares.
    Declared(super::ResolvedFunctionOverrideTarget),
    /// The `invoke` the interface inherits from its function-type supertype
    /// (`fun interface F : () -> Unit`); a function type declares no method of its own.
    FunctionTypeInvoke,
}

/// Checked payload for one platform-type narrowing. This is language-level Java interop behavior,
/// not a JVM linkage decision: every target either realizes the same yields-or-throws boundary or
/// diagnoses that it cannot support Java platform values.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirPlatformNarrowing {
    /// The checked producer's name; `None` for a value kotlinc cannot name, such as a block's.
    pub message: Option<Box<str>>,
    /// The Kotlin-declared property whose read is the checked value. kotlinc describes such a read
    /// by how it is realized (the field, or a synthetic accessor), which only the emitter chooses,
    /// so the check carries the property instead of a description.
    pub kotlin_property: Option<Box<str>>,
    /// The consumer the narrowed value reaches.
    pub site: FirPlatformNarrowingSite,
}

/// Where a narrowed platform value is consumed. kotlinc's `-Xno-receiver-assertions` removes the
/// checks of exactly the values that reach an extension receiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirPlatformNarrowingSite {
    /// An argument, an assignment, a returned value or any other non-receiver consumer.
    Value,
    /// The receiver of an extension call, written or through an operator convention.
    ExtensionReceiver,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirReceiver {
    pub value: FirExprId,
    pub conversion: Option<FirConversion>,
}

/// One value whose consumer type and representation conversion were fixed by the checker. This is
/// used where source order is positional but there is no callable parameter identity, such as a
/// builtin array/String index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirConvertedValue {
    pub value: FirExprId,
    pub conversion: Option<FirConversion>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirTypeParameterRef {
    Module(TypeParameterId),
    External {
        callable: ExternalCallableId,
        ordinal: u32,
    },
}

impl From<TypeParameterId> for FirTypeParameterRef {
    fn from(parameter: TypeParameterId) -> Self {
        Self::Module(parameter)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirTypeSubstitution {
    pub parameter: FirTypeParameterRef,
    /// Whether this exact declaration parameter carries Kotlin's `reified` capability.
    pub reified: bool,
    pub value: ResolvedTy,
    /// Classifier a reified operation records. Equals [`Self::value`] except when that argument is
    /// an intersection: the frontend selects the single common supertype, and a backend encodes
    /// this identity without walking a classifier hierarchy.
    pub reified_runtime: ResolvedTy,
    /// Additional constituents of an inferred flow-intersection type argument. `value` is the
    /// primary/JVM-erasure constituent; these bounds retain the rest of the checked Kotlin type for
    /// reified inline operations without introducing a lookup-visible synthetic classifier.
    pub additional_bounds: Box<[ResolvedTy]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirVarargElement {
    pub value: FirExprId,
    pub spread: bool,
    pub conversion: Option<FirConversion>,
}

/// One checker-typed element of a compiler-provided array construction. This is not a call-site
/// vararg mapping: the selected synthetic declaration has already been replaced by its semantic
/// array construction before FIR is published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirArrayElement {
    pub value: FirExprId,
    pub spread: bool,
    pub conversion: Option<FirConversion>,
}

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
        declaration: Option<super::ResolvedFunctionOverrideTarget>,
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
    pub delegated_forwarder: Option<super::ResolvedDelegatedMemberId>,
}

/// What a frontend plugin substitutes for its markers in the compiled body a call inlines: the
/// checked operand that replaces them, and the marker shapes it answers for, under the reified
/// type parameter at `type_parameter` among the callee's declared type parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct FirReifiedPluginMarker {
    pub type_parameter: usize,
    pub stubs: &'static [crate::plugins::PluginMarkerStub],
    pub operand: FirExprId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LocalBinding {
    pub(crate) value: LocalValueId,
    /// Storage/IR type of the binding (`componentN()` return type for immutable positional
    /// destructuring, declared type otherwise).
    pub(crate) ty: ResolvedTy,
    /// Source-declared type of the binding, used to detect smart casts separately from reads of
    /// a wider explicit type annotation.
    pub(crate) declared_ty: ResolvedTy,
    /// A `var` (or `lateinit var`): the binding can be reassigned after it is read.
    pub(crate) mutable: bool,
    pub(crate) lateinit: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DelegateStorage {
    Local(LocalBinding),
    ClassField(ClassCaptureBinding),
}

impl DelegateStorage {
    pub(crate) const fn ty(self) -> ResolvedTy {
        match self {
            Self::Local(binding) => binding.ty,
            Self::ClassField(binding) => binding.ty,
        }
    }

    pub(crate) const fn local(self) -> Option<LocalBinding> {
        match self {
            Self::Local(binding) => Some(binding),
            Self::ClassField(_) => None,
        }
    }
}

/// A constructor declaration identity after overload selection. Module constructors use their
/// stable callable identity. Dependency constructors retain a backend-neutral classifier and
/// semantic parameter signature; a backend maps that exact declaration to physical linkage.
#[derive(Clone, Debug, PartialEq)]
pub enum FirConstructorTarget {
    Module {
        declaration: CallableId,
        annotation: Option<Box<FirAnnotationConstruction>>,
    },
    External {
        declaration: ExternalCallableId,
        classifier: TypeName,
        parameters: Box<[ResolvedTy]>,
        /// The selected constructor's parameters before classifier type-argument substitution,
        /// parallel to `parameters`. `Holder<T>(T)` selected as `Holder(Money)` keeps `T` here
        /// while `parameters` holds `Money`; a target representing values across erasure needs
        /// the declaration's slot, not the call site's specialization.
        declared_parameters: Box<[ResolvedTy]>,
        annotation: Option<Box<FirAnnotationConstruction>>,
    },
}

impl FirConstructorTarget {
    fn storage_payload_bytes(&self) -> usize {
        match self {
            Self::Module { annotation, .. } => annotation
                .as_ref()
                .map_or(0, |annotation| annotation.storage_payload_bytes()),
            Self::External {
                parameters,
                declared_parameters,
                annotation,
                ..
            } => {
                (parameters.len() + declared_parameters.len()) * std::mem::size_of::<ResolvedTy>()
                    + annotation
                        .as_ref()
                        .map_or(0, |annotation| annotation.storage_payload_bytes())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FirConstructorCall {
    pub target: FirConstructorTarget,
    /// Leading classifier context parameters already present in `parameter_types` and
    /// `arguments`. They are physical constructor inputs but do not participate in source value-
    /// parameter default-mask ordinals.
    pub context_parameter_count: u32,
    /// Semantic type of the compiler-supplied enclosing-instance parameter. This is separate from
    /// source value parameters, so default-mask ordinals and source argument mapping remain stable.
    /// It is present exactly when `outer_receiver` supplies an `inner` constructor receiver.
    pub outer_parameter: Option<ResolvedTy>,
    pub outer_receiver: Option<FirReceiver>,
    /// Compiler capture operands that must cross a separately streamed body boundary. `None`
    /// means the construction is in the FIR body that declares the local classifier, whose
    /// checked `LocalDeclaration` supplies the same capture prefix.
    pub external_capture_arguments: Option<Box<[FirConstructorCaptureArgument]>>,
    /// Final call-site-applied source value-parameter types. Constructor lowering consumes these
    /// directly; the stable declaration signature remains available separately for target ABI.
    pub parameter_types: Box<[ResolvedTy]>,
    pub arguments: Box<[FirCallArgument]>,
    pub substitutions: Box<[FirTypeSubstitution]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirPluginOperand {
    pub value: FirExprId,
    pub conversion: Option<FirConversion>,
}

impl FirConstructorCall {
    fn storage_payload_bytes(&self) -> usize {
        self.target.storage_payload_bytes()
            + self.parameter_types.len() * std::mem::size_of::<ResolvedTy>()
            + self.arguments.len() * std::mem::size_of::<FirCallArgument>()
            + self
                .external_capture_arguments
                .as_ref()
                .map_or(0, |arguments| {
                    arguments.len() * std::mem::size_of::<FirConstructorCaptureArgument>()
                })
            + self
                .arguments
                .iter()
                .map(FirCallArgument::storage_payload_bytes)
                .sum::<usize>()
            + self.substitutions.len() * std::mem::size_of::<FirTypeSubstitution>()
    }
}

/// One checked compiler-capture operand for a local-class construction outside the FIR body that
/// declares the class. `shared_cell_holder` distinguishes the invisible physical cell operand from
/// an ordinary Kotlin value read without exposing any backend storage type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirConstructorCaptureArgument {
    pub value: FirExprId,
    pub shared_cell_holder: bool,
}

impl FirCallArgument {
    fn storage_payload_bytes(&self) -> usize {
        match self {
            FirCallArgument::Vararg { elements, .. } => {
                elements.len() * std::mem::size_of::<FirVarargElement>()
            }
            FirCallArgument::Expression { .. } | FirCallArgument::Default { .. } => 0,
        }
    }
}

impl FirReferenceAdaptation {
    fn storage_payload_bytes(&self) -> usize {
        self.arguments.len() * std::mem::size_of::<FirAdaptedReferenceArgument>()
            + self
                .arguments
                .iter()
                .map(|argument| match argument {
                    FirAdaptedReferenceArgument::Vararg { values, .. } => {
                        values.len() * std::mem::size_of::<u32>()
                    }
                    FirAdaptedReferenceArgument::Value(_)
                    | FirAdaptedReferenceArgument::Context
                    | FirAdaptedReferenceArgument::Default => 0,
                })
                .sum::<usize>()
            + self.parameter_types.len() * std::mem::size_of::<ResolvedTy>()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirJumpKind {
    /// Return to the current callable body (`target_depth == 0`) or through that many enclosing
    /// inline-lambda bodies. The checker resolves the source label once; lowering never sees it.
    Return { target_depth: u32 },
    /// Break from a loop in this FIR body (`target_depth == 0`) or through that many enclosing
    /// inline-spliced lambda bodies. A non-inline body can never publish a nonzero depth.
    Break { target_depth: u32 },
    /// Continue a loop in this FIR body or an enclosing inline-spliced lambda body.
    Continue { target_depth: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirControlTargetKind {
    Body(BodyOwnerId),
    Loop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirControlTarget {
    pub origin: OriginId,
    pub kind: FirControlTargetKind,
}

/// One anonymous-object super-constructor argument evaluated at the construction site and forwarded
/// through a synthetic constructor parameter. `type_operator_shells` is the number of source casts
/// and not-null assertions that stay inside the anonymous constructor around that value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirAnonymousSuperArgument {
    pub slot: u32,
    pub value: FirExprId,
    pub type_operator_shells: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirAnonymousObject {
    pub declaration: DeclarationId,
    pub captures: Box<[FirLocalClassCapture]>,
    /// `order[position]` is the capture field at that constructor position. The same first-use
    /// permutation a local class records on its declaration.
    pub capture_order: Box<[u32]>,
    pub super_arguments: Box<[FirAnonymousSuperArgument]>,
    /// The declaration's source lines. An object a foreign inline template declares is lowered
    /// after its own file's syntax is gone, so they travel with the checked expression.
    pub decl_line: u32,
    pub decl_start_line: u32,
    pub decl_end_line: u32,
    /// The source lines of each declared method, for the same reason as the object's own.
    pub method_lines: Box<[FirMethodLines]>,
}

/// The source lines of one method of an anonymous object, keyed by its stable declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirMethodLines {
    pub declaration: DeclarationId,
    pub decl_line: u32,
    pub signature_line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirLocalCallableRef {
    /// Zero denotes the current FIR body; one denotes its immediately enclosing body.
    pub body_depth: u32,
    pub callable: LocalCallableId,
    /// Stable declaration-stream identity. The owner prevents ordinals from distinct bounded
    /// source units colliding while a file is streamed through common lowering.
    pub declaration: Option<BodyLocalCallableDeclarationId>,
    /// Present only when the target lives outside the independently streamed body containing this
    /// reference. Each expression is the checker-published physical closure argument in target ABI
    /// order; an empty slice therefore distinguishes an external capture-free target from an
    /// ordinary nested-body reference.
    pub external_capture_arguments: Option<Box<[FirExprId]>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirTypeOperation {
    Is(FirTypeTestPlan),
    NotIs(FirTypeTestPlan),
    Cast(FirCastPlan),
    SafeCast(FirCastPlan),
    NotNullAssertion,
}

/// Resolver-finalized facts of a checked cast `x as T` or `x as? T`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FirCastPlan {
    /// What the cast checks at run time when `T` is a type parameter: its erasure, the first
    /// upper bound reached through nested parameters. `None` for any other target, which is
    /// checked as written.
    pub erased: Option<Ty>,
    /// The operand's smart cast to `T` is published by a kotlinc defect that does not check the
    /// cast again (`WhileBreakPublishesFalseEdge`), so `x as? T` answers `x` unchecked.
    pub trusts_smart_cast: bool,
    /// The operand's type and `T` erase to one classifier, as for an `is` test: the cast changes
    /// only type arguments or nullability.
    pub same_erased_upper_bound: bool,
    /// The operand's class is already a subtype of `T`'s, or the same class with other type
    /// arguments, nullability aside (`x as Any`, `x as X` over an `X`): the cast checks no class
    /// at run time. Whether a null operand is rejected is the representation's decision, as
    /// kotlinc's boxed value-class casts show.
    pub statically_satisfied: bool,
    /// The parameter names the target's function types were written with, interned in the body
    /// ([`FirBody::cast_parameter_names`]); `None` when the target spells none.
    pub parameter_names: Option<FirCastParameterNamesId>,
    /// The type flow narrowed the operand read to, when it differs from the stored type the cast
    /// takes the operand at.
    pub narrowed_operand: Option<Ty>,
    /// The declared type of the property the cast reads, when a smart cast narrowed that read:
    /// the cast takes the declared value, and the plan's other facts are about that type.
    pub declared_operand: Option<Ty>,
}

/// Resolver-finalized facts used only by runtime type tests. Casts and null assertions carry no
/// such plan, so an impossible operation/plan pairing is explicit at the checked boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirTypeTestPlan {
    pub same_erased_upper_bound: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirUnaryOperation {
    Negate,
    BooleanNot,
    Identity,
    Increment,
    Decrement,
    BitwiseNot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirBinaryOperation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    BooleanAnd,
    BooleanOr,
    ReferentialEqual,
    ReferentialNotEqual,
    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,
    ShiftLeft,
    ShiftRight,
    UnsignedShiftRight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirCallableReferenceBinding {
    Static,
    Bound,
    Unbound,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FirCallableReferenceTarget {
    Module {
        callable: CallableId,
        /// The selected vararg array when its element is specialized by a bound receiver's
        /// classifier's applied type arguments.
        bound_member_vararg: Option<ResolvedTy>,
    },
    /// Reference to an exact compiler-supplied Kotlin array-factory declaration. The provider tag
    /// proves the declaration identity; these checked semantic types are the complete construction
    /// plan, so common lowering never reopens lookup or asks a backend for a nonexistent method.
    /// `declaration` is the provider's identity of the factory, which the reference reflects.
    ArrayFactory {
        declaration: ExternalCallableId,
        operation: crate::types::ArrayFactoryKind,
        array_type: ResolvedTy,
        element_type: ResolvedTy,
        parameters: Box<[ResolvedTy]>,
    },
    /// A reference to a selected CONSTRUCTOR (`::A`). It is not an ordinary callable reference: the
    /// adapter must construct rather than call, so both the operation and declaration provenance
    /// have to survive to lowering.
    Constructor {
        target: FirConstructorTarget,
        classifier: crate::types::TypeName,
        /// Inner-class outer instance type. `binding` says whether it is captured or supplied as
        /// the leading unbound reference parameter; ordinary/nested constructors leave it absent.
        outer: Option<ResolvedTy>,
        parameters: Box<[ResolvedTy]>,
        /// Position of the vararg in `parameters`, excluding the enclosing instance.
        vararg_parameter: Option<u32>,
        result: ResolvedTy,
    },
    External {
        declaration: ExternalCallableId,
        /// Exact singleton receiver selected for the referenced callable. Like the corresponding
        /// call-target field, this is a checked call-site fact rather than provider reconstruction.
        singleton_dispatch: Option<crate::types::TypeName>,
        default_provider: Option<ExternalCallableId>,
        receiver: Option<ResolvedTy>,
        /// The provider's declared extension receiver before call-site substitution, exactly as an
        /// ordinary external call records it.
        declared_receiver: Option<ResolvedTy>,
        extension_receiver: bool,
        parameters: Box<[ResolvedTy]>,
        /// Position of the vararg in `parameters`, excluding dispatch or extension receivers.
        vararg_parameter: Option<u32>,
        result: ResolvedTy,
        /// The provider's declared result before call-site substitution.
        declared_result: Option<ResolvedTy>,
        /// Semantic declaration role of the selected callable, including one inherited by an
        /// override. The generated adapter call preserves the same checked identity as a direct
        /// call and must not reconstruct it from owner or name spellings.
        semantic_role: Option<crate::types::SemanticCallRole>,
        /// Exact declarations the referenced declaration overrides; see
        /// [`FirCallTarget::External`]'s field of the same name.
        overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
        /// The declaration itself is `suspend`; a suspend-converted reference to an ordinary
        /// function is not.
        suspend: bool,
        /// The referenced declaration's inline kind, as a direct call of it records: the
        /// generated adapter's call is that declaration's call.
        inline: InlineKind,
    },
    Classifier {
        classifier: crate::types::TypeName,
        operation: FirClassifierCallable,
        parameters: Box<[ResolvedTy]>,
        result: ResolvedTy,
    },
}

impl From<CallableId> for FirCallableReferenceTarget {
    fn from(target: CallableId) -> Self {
        Self::Module {
            callable: target,
            bound_member_vararg: None,
        }
    }
}

impl FirCallableReferenceTarget {
    pub const fn module(&self) -> Option<CallableId> {
        match self {
            Self::Module { callable, .. } => Some(*callable),
            Self::ArrayFactory { .. }
            | Self::Constructor { .. }
            | Self::External { .. }
            | Self::Classifier { .. } => None,
        }
    }

    fn storage_payload_bytes(&self) -> usize {
        match self {
            Self::Module { .. } => 0,
            Self::ArrayFactory { parameters, .. } => {
                (2 + parameters.len()) * std::mem::size_of::<ResolvedTy>()
            }
            Self::Constructor {
                target,
                outer,
                parameters,
                ..
            } => {
                target.storage_payload_bytes()
                    + parameters.len() * std::mem::size_of::<ResolvedTy>()
                    + usize::from(outer.is_some()) * std::mem::size_of::<ResolvedTy>()
            }
            Self::External {
                receiver,
                parameters,
                ..
            } => {
                parameters.len() * std::mem::size_of::<ResolvedTy>()
                    + usize::from(receiver.is_some()) * std::mem::size_of::<ResolvedTy>()
            }
            Self::Classifier { parameters, .. } => {
                parameters.len() * std::mem::size_of::<ResolvedTy>()
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirAdaptedReferenceArgument {
    Value(u32),
    /// A leading context parameter, taken in order from the reference's context arguments.
    Context,
    Default,
    Vararg {
        values: Box<[u32]>,
        whole_array: bool,
        /// The checker's record that kotlinc mapped the single collected input as the whole array
        /// before binding the vararg's element type to it (KT-90169). The input is still
        /// collected, but the reference reports no vararg conversion.
        mapped_whole: bool,
        /// Whether any target parameter up to and including this vararg parameter declares a default
        /// argument: kotlinc 2.4 (`!ConstructorReferenceReportsVarargConversion`) stops checking for
        /// vararg conversion once it encounters a defaulted parameter.
        default_at_or_before: bool,
        /// The declaration's vararg parameter type under the reference's specialization, which a
        /// collected vararg is built as.
        array_type: ResolvedTy,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirReferenceAdaptation {
    /// Target-parameter plan in declaration order. Value ordinals address the adapter function's
    /// parameters; defaults and varargs are final checker decisions.
    pub arguments: Box<[FirAdaptedReferenceArgument]>,
    pub parameter_types: Box<[ResolvedTy]>,
    pub result_type: ResolvedTy,
    pub suspend_conversion: bool,
}

impl FirReferenceAdaptation {
    /// Whether the reference differs from a plain one to the same declaration: binding context
    /// arguments alone is not an adaptation, since kotlinc keeps the plain reference for a
    /// reference whose value parameters pass through in order.
    pub fn changes_invocation(&self, declaration_result: Ty) -> bool {
        let mut next = None;
        let identity = self.arguments.iter().all(|argument| match argument {
            FirAdaptedReferenceArgument::Context => true,
            FirAdaptedReferenceArgument::Value(ordinal) => {
                let in_order = next.is_none_or(|expected| *ordinal == expected);
                next = Some(*ordinal + 1);
                in_order
            }
            _ => false,
        });
        !identity
            || self.suspend_conversion
            || (self.result_type.get() == Ty::Unit && declaration_result != Ty::Unit)
    }

    /// Whether the reference reports a vararg conversion: it collects inputs into a vararg that
    /// kotlinc's argument mapping did not take as the whole array. Prior to
    /// `reports_empty_and_after_default` (`!ConstructorReferenceReportsVarargConversion`), kotlinc
    /// omits the flag when no arguments are collected or when a default parameter occurs at or
    /// before the vararg parameter.
    pub fn vararg_conversion(&self, reports_empty_and_after_default: bool) -> bool {
        self.arguments.iter().any(|argument| {
            matches!(
                argument,
                FirAdaptedReferenceArgument::Vararg {
                    values,
                    whole_array: false,
                    mapped_whole: false,
                    default_at_or_before,
                    ..
                } if reports_empty_and_after_default
                    || (!values.is_empty() && !*default_at_or_before)
            )
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FirConstant {
    Int(i64),
    Long(i64),
    UInt(i64),
    ULong(i64),
    Double(f64),
    Float(f32),
    Boolean(bool),
    String(KtString),
    Char(u16),
    Null,
}

/// Checked, source-oriented expression shapes. Operations whose Kotlin meaning depends on lookup or
/// conventions carry a [`FirCall`]; syntax spellings never select behavior after this point.
#[derive(Clone, Debug, PartialEq)]
pub enum FirExprKind {
    Constant(FirConstant),
    /// Super-constructor operand evaluated at an anonymous object's construction site.
    /// `slot` is the selected superclass parameter. Lowering binds it once to the synthetic
    /// constructor parameter for that slot. It is not a value, and it is not a null stand-in.
    ForwardedSuperArgument {
        slot: u32,
    },
    AnnotationArray(Box<[FirExprId]>),
    ArrayLiteral {
        array_type: ResolvedTy,
        elements: Box<[FirArrayElement]>,
        /// Whether the array is a vararg factory's argument (`arrayOf(…)`, `intArrayOf(…)`), which
        /// kotlinc replaces the call by, rather than `emptyArray()`, a call of its own.
        vararg_factory: bool,
    },
    /// A checker-selected sized array construction. `initializer`, when present, is the already
    /// checked `(Int) -> element_type` function value. Common lowering may synthesize allocation
    /// and fill control flow, but performs no callable lookup or type inference.
    ArrayConstruction {
        array_type: ResolvedTy,
        element_type: ResolvedTy,
        size: FirExprId,
        size_conversion: Option<FirConversion>,
        initializer: Option<FirExprId>,
    },
    /// Runtime receiver already selected from the lexical receiver tower. `depth` is nearest-first;
    /// `current` distinguishes the active `this` from an enclosing captured receiver at that rung.
    ImplicitReceiver {
        current: bool,
        depth: u32,
    },
    /// A receiver reached by following the semantic enclosing-instance edges of `inner`
    /// classifiers from the current dispatch receiver. The declarations are ordered from the
    /// current classifier outwards and name the exact edges selected by resolution; no field name,
    /// field ordinal, or other backend storage decision is part of checked FIR.
    EnclosingReceiver {
        path: Box<[DeclarationId]>,
    },
    CapturedImplicitReceiver {
        enclosing_depth: u32,
        current: bool,
        depth: u32,
        path: Box<[DeclarationId]>,
    },
    /// Singleton declaration selected by ordinary resolution. Target storage is not part of FIR.
    SingletonValue {
        classifier: TypeName,
    },
    /// Enum entry selected during resolution; `self_receiver` keeps an enclosing-entry receiver.
    EnumEntry {
        classifier: TypeName,
        ordinal: u32,
        name: Box<str>,
        self_receiver: Option<FirExprId>,
    },
    ClassifierPropertyRead {
        owner: TypeName,
        property: FirClassifierProperty,
    },
    ValueRead(LocalValueId),
    CapturedValueRead {
        enclosing_depth: u32,
        source: LocalValueId,
    },
    /// A checked read of language-level `lateinit` local storage. The operand identifies the
    /// already-selected lexical or captured value; the source name is retained only for the
    /// required uninitialized-property exception, never for lookup.
    LateinitRead {
        value: FirExprId,
        name: Box<str>,
    },
    /// Read a checker-selected storage field of the current classifier-like declaration. Enum
    /// entries are stable owners here as well: their anonymous subclass is realized only after
    /// FIR, but lowering never has to reconstruct that ownership from the enclosing enum.
    ClassStorageRead {
        owner: DeclarationId,
        field: u32,
    },
    /// Read a local-class capture from the constructor prefix. Delegation and defaults run before
    /// its field is readable from `this`, so this source is explicit in FIR.
    ConstructorCaptureRead {
        owner: DeclarationId,
        field: u32,
        shared_cell: bool,
        /// Where the value is: the prefix parameter itself, or this body's capture of it.
        site: super::FirConstructorCaptureSite,
    },
    /// Read, in a callable nested in a local class's member, the class capture field's value that
    /// the callable captured from the member (see [`FirCaptureSource::ClassStorage`]).
    /// `enclosing_depth` names the body whose capture table holds it.
    ClassStorageCaptureRead {
        owner: DeclarationId,
        field: u32,
        shared_cell: bool,
        enclosing_depth: u32,
    },
    /// Read a language-level class context from the constructor's semantic prefix. `parameter` is
    /// its declaration ordinal, not a storage-field or backend ABI identity.
    ConstructorContextRead {
        owner: DeclarationId,
        parameter: u32,
    },
    /// Read the element of a shared mutable-local cell stored in a local classifier capture field.
    ClassStorageSharedRead {
        owner: DeclarationId,
        field: u32,
    },
    /// Write a shared mutable-local cell in this or an enclosing local classifier. Its synthetic
    /// field stays immutable; `element` is the declared cell type, not inferred from the RHS.
    ClassStorageSharedWrite {
        owner: DeclarationId,
        enclosing_depth: u32,
        field: u32,
        element: ResolvedTy,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    /// Write the shared cell a nested callable captured from its local class member (see
    /// [`FirCaptureSource::ClassStorage`]); `element` is the captured cell's exact declared type.
    ClassStorageCaptureSharedWrite {
        owner: DeclarationId,
        field: u32,
        element: ResolvedTy,
        value: FirExprId,
        conversion: Option<FirConversion>,
        enclosing_depth: u32,
    },
    /// Write through a shared capture in the constructor prefix before its field is readable from
    /// `this`; `element` is the captured cell's exact declared type.
    ConstructorCaptureSharedWrite {
        owner: DeclarationId,
        field: u32,
        element: ResolvedTy,
        value: FirExprId,
        conversion: Option<FirConversion>,
        /// Where the cell is: the prefix parameter itself, or this body's capture of it.
        site: super::FirConstructorCaptureSite,
    },
    /// Read a generated capture field through one or more enclosing local-class instances.
    EnclosingClassStorageRead {
        owner: DeclarationId,
        enclosing_depth: u32,
        field: u32,
        shared_cell: bool,
    },
    /// Read a local-class capture through a receiver captured by a lifted local callable. `path`
    /// is the checked inner-class chain from `receiver` to the capture `owner`.
    CapturedClassStorageRead {
        owner: DeclarationId,
        receiver: FirExprId,
        path: Box<[DeclarationId]>,
        field: u32,
        shared_cell: bool,
    },
    /// Write the shared cell stored in a checked local-class capture field through an explicitly
    /// captured class receiver. `element` is the captured cell's exact declared type.
    CapturedClassStorageSharedWrite {
        owner: DeclarationId,
        receiver: FirExprId,
        path: Box<[DeclarationId]>,
        field: u32,
        element: ResolvedTy,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    CapturedValueWrite {
        enclosing_depth: u32,
        source: LocalValueId,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    ValueWrite {
        target: LocalValueId,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    PropertyRead {
        target: FirPropertyTarget,
        dispatch_receiver: Option<FirReceiver>,
        extension_receiver: Option<FirReceiver>,
        context_arguments: Box<[FirReceiver]>,
        substitutions: Box<[FirTypeSubstitution]>,
        delegated_forwarder: Option<super::ResolvedDelegatedMemberId>,
    },
    PropertyWrite {
        target: FirPropertyTarget,
        dispatch_receiver: Option<FirReceiver>,
        extension_receiver: Option<FirReceiver>,
        context_arguments: Box<[FirReceiver]>,
        value: FirExprId,
        conversion: Option<FirConversion>,
        substitutions: Box<[FirTypeSubstitution]>,
        delegated_forwarder: Option<super::ResolvedDelegatedMemberId>,
    },
    /// The accessor soft-keyword `field`, bound by the checker to its stable property declaration.
    /// Raw read of a `lateinit` backing field for `::v.isInitialized`. Distinct from
    /// [`Self::BackingFieldRead`], whose realization inserts the uninitialized-access THROW — the
    /// initialization test must observe the raw `null`, not raise.
    LateinitFieldRead {
        target: PropertyId,
        dispatch_receiver: Option<FirReceiver>,
    },
    BackingFieldRead {
        target: PropertyId,
        dispatch_receiver: Option<FirReceiver>,
    },
    BackingFieldWrite {
        target: PropertyId,
        dispatch_receiver: Option<FirReceiver>,
        value: FirExprId,
        conversion: Option<FirConversion>,
    },
    /// Exact implementation plan attached by a frontend plugin after ordinary declaration and
    /// overload selection. The operation name is private to that plugin; operands already carry
    /// their checked target conversions and resolved classifier data uses stable identities.
    PluginExpression {
        plugin: &'static str,
        operation: &'static str,
        data: Box<[TypeName]>,
        types: Box<[ResolvedTy]>,
        operands: Box<[FirPluginOperand]>,
    },
    Call(FirCall),
    ConstructorCall(FirConstructorCall),
    AnonymousObject(FirAnonymousObject),
    LocalCall {
        target: FirLocalCallableRef,
        extension_receiver: Option<FirReceiver>,
        arguments: Box<[FirCallArgument]>,
        /// Checker-applied value parameters, including context slots but excluding the extension
        /// receiver and lifted captures. Varargs retain their complete selected array type.
        parameter_types: Box<[ResolvedTy]>,
        type_arguments: Box<[ResolvedTy]>,
    },
    /// Invocation of an already-typed function value. The callable expression, optional reflection
    /// interface owner (when invoked as e.g. `KProperty0`), and final parameter types are semantic
    /// inputs; lowering only chooses their backend representation.
    FunctionInvoke {
        callee: FirExprId,
        context_arguments: Box<[FirReceiver]>,
        arguments: Box<[FirCallArgument]>,
        parameter_types: Box<[ResolvedTy]>,
        result: ResolvedTy,
        suspend: bool,
        owner: Option<crate::types::TypeName>,
    },
    /// A receiver-function value with its extension receiver bound by `receiver.(callable)`.
    /// The target invocation shape and exact receiver parameter are checker-owned; common lowering
    /// only synthesizes the forwarding closure described here.
    ExtensionFunctionBinding {
        receiver: FirReceiver,
        callable: FirExprId,
        target_parameters: Box<[ResolvedTy]>,
        receiver_parameter: u32,
        target_result: ResolvedTy,
        suspend: bool,
    },
    /// Bound reference to the selected `invoke` operation of a function value. The captured value
    /// and both final callable shapes are sufficient to synthesize a forwarding closure; no
    /// classifier/member lookup is permitted after this point.
    FunctionInvokeReference {
        callee: FirExprId,
        target_parameters: Box<[ResolvedTy]>,
        target_result: ResolvedTy,
        target_suspend: bool,
        reference_parameters: Box<[ResolvedTy]>,
        reference_result: ResolvedTy,
        suspend: bool,
        /// The expression's public type is a reflection classifier (`KFunction` /
        /// `KSuspendFunction`), not a function type. The JVM must realize the value as a
        /// `FunctionReference`, which implements that classifier; a function-typed context stays
        /// a plain function value.
        reflective: bool,
    },
    ComparisonCall {
        operation: FirBinaryOperation,
        call: FirCall,
    },
    ContainmentCall {
        call: FirCall,
        negated: bool,
    },
    CallableReference {
        target: FirCallableReferenceTarget,
        /// Exact callable shape selected by the checker. This remains a function type even when
        /// the expression's public type is a reflective `KFunction` classifier.
        function_type: ResolvedTy,
        reflective: bool,
        binding: FirCallableReferenceBinding,
        dispatch_receiver: Option<FirReceiver>,
        extension_receiver: Option<FirReceiver>,
        /// Values selected at the reference site for the declaration's leading context
        /// parameters (`CallableReferencesToContextual`), evaluated once when the reference is
        /// created and bound into it.
        context_arguments: Box<[FirReceiver]>,
        substitutions: Box<[FirTypeSubstitution]>,
        adaptation: Option<Box<FirReferenceAdaptation>>,
        reflection_owner: Option<crate::types::TypeName>,
    },
    LocalCallableReference {
        target: FirLocalCallableRef,
        function_type: ResolvedTy,
        reflective: bool,
        extension_receiver: Option<FirReceiver>,
        /// Values selected at the reference site for the local function's leading context
        /// parameters, bound into the reference exactly as for any other declaration.
        context_arguments: Box<[FirReceiver]>,
        adaptation: Option<Box<FirReferenceAdaptation>>,
        type_arguments: Box<[ResolvedTy]>,
    },
    /// Reflection value supplied to a checked local delegated-property convention call: the
    /// property, and its `ordinal` among its lexical class's local delegated properties.
    LocalPropertyReference {
        name: Box<str>,
        property_type: ResolvedTy,
        /// The local delegated property's declaration identity. Every convention call of one
        /// declaration names it, wherever the read or write is; two declarations never share it,
        /// whatever their names or origins.
        declaration: LocalDelegatedPropertyId,
        mutable: bool,
        ordinal: u32,
    },
    /// One checked read/write of a local delegated property. The selected convention lives in the
    /// body's [`FirLocalDelegatePlan`]; operands remain explicit so targets can choose their own
    /// realization without repeating lookup or argument mapping.
    LocalDelegateAccess {
        plan: LocalDelegatedPropertyId,
        delegate: FirExprId,
        dispatch_receiver: Option<FirReceiver>,
        value: Option<FirExprId>,
    },
    PropertyReference {
        target: FirPropertyReferenceTarget,
        /// Exact getter/invocation shape, independent of the nominal `KProperty` expression type.
        function_type: ResolvedTy,
        reflective: bool,
        binding: FirCallableReferenceBinding,
        dispatch_receiver: Option<FirReceiver>,
        extension_receiver: Option<FirReceiver>,
        /// Values the reference site selected for the declaration's leading context parameters
        /// (`CallableReferencesToContextual`); empty for any other reference.
        context_arguments: Box<[FirReceiver]>,
        mutable: bool,
        substitutions: Box<[FirTypeSubstitution]>,
        adaptation: Option<Box<FirReferenceAdaptation>>,
    },
    ClassLiteral {
        classifier: Option<ResolvedTy>,
        value: Option<FirExprId>,
    },
    TypeOperation {
        operation: FirTypeOperation,
        operand: FirExprId,
        target: ResolvedTy,
    },
    /// An implicit adaptation selected by checking. The child retains its source type while this
    /// node publishes the exact assignment/data-flow boundary consumed by common lowering.
    ImplicitConversion {
        value: FirExprId,
        conversion: FirConversion,
    },
    Unary {
        operation: FirUnaryOperation,
        operand: FirExprId,
    },
    Binary {
        operation: FirBinaryOperation,
        lhs: FirExprId,
        rhs: FirExprId,
        zero_divisor: Option<crate::ir::ZeroDivisorCheck>,
        source_operator: bool,
    },
    /// Source `==`/`!=` with the equality mode the checker selected from the static operand types.
    Equality {
        operation: FirBinaryOperation,
        mode: crate::types::EqualityMode,
        lhs: FirExprId,
        rhs: FirExprId,
    },
    /// Kotlin structural equality between one nullable primitive wrapper and its non-null primitive.
    /// The wrapper is null-tested and unboxed before primitive comparison; this is a frontend-selected
    /// semantic operation, not a physical-type guess left to a backend.
    NullablePrimitiveComparison {
        operation: FirBinaryOperation,
        nullable: FirExprId,
        primitive: FirExprId,
        primitive_ty: ResolvedTy,
        /// The nullable operand is the source's left one; source order is evaluation order.
        nullable_first: bool,
    },
    /// Kotlin numeric equality between two nullable scalar values. Same-primitive non-floating
    /// pairs (`Int?`, `Long?`, `Byte?`, `Short?`) lower directly to structural equality (after
    /// `safe_numeric_conversion` when promoted to `Int?`). Floating and mixed-type pairs expand
    /// null handling and conversions to `comparison` before IEEE/primitive equality.
    NullableNumericComparison {
        operation: FirBinaryOperation,
        lhs: FirExprId,
        rhs: FirExprId,
        lhs_primitive: ResolvedTy,
        rhs_primitive: ResolvedTy,
        comparison: ResolvedTy,
    },
    /// `ends_inlined_call`: the selected range declaration is an inline function (`UInt.rangeTo`)
    /// that this construction realizes in place of the body kotlinc inlines. `declaration` is that
    /// selected dependency declaration, which a target that does not lay out the range class
    /// calls to build it.
    Range {
        operation: FirRangeOperation,
        start: FirExprId,
        start_type: ResolvedTy,
        end: FirExprId,
        end_type: ResolvedTy,
        ends_inlined_call: bool,
        declaration: Option<crate::fir::ExternalCallableId>,
    },
    /// Null-guarded member/extension selection. The nested selector owns the receiver exactly once;
    /// lowering guards that selected receiver and never repeats lookup or overload selection.
    SafeCall {
        receiver: FirReceiver,
        selector: FirExprId,
    },
    Elvis {
        lhs: FirExprId,
        rhs: FirExprId,
    },
    StringTemplate(Box<[FirExprId]>),
    Throw(FirExprId),
    Jump {
        kind: FirJumpKind,
        target: ControlTargetId,
        value: Option<FirExprId>,
    },
    Lambda {
        callable: LocalCallableId,
        /// Declaration-owned type parameters the checked function type names, closed over their
        /// bounds in first-use order. An inference variable has no stable declaration and is absent.
        type_parameters: Box<[TypeParameterId]>,
        body: Box<FirBody>,
    },
    Try {
        body: FirExprId,
        catches: Box<[FirCatch]>,
        finally: Option<FirExprId>,
    },
    Conditional {
        condition: FirExprId,
        then_branch: FirExprId,
        then_conversion: Option<FirConversion>,
        /// The written `else`, or the checker's empty `Unit` block when the source has none.
        else_branch: FirExprId,
        else_conversion: Option<FirConversion>,
        /// The checker's verdict on whether fir2ir types this `if` by its checked result
        /// (`isDeeplyProperlyExhaustive`): the source wrote the `else`, and an `else if` chain
        /// ending it is deeply exhaustive too. Otherwise the `if` is a `Unit` statement.
        deeply_exhaustive: bool,
    },
    When {
        subject: Option<FirExprId>,
        /// Exact local declared by `when (val subject = value)`. Lowering reads this identity
        /// directly instead of reconstructing it from an IR expression or allocating a copy.
        subject_variable: Option<LocalValueId>,
        branches: Box<[FirWhenBranch]>,
        /// The checker's verdict on whether fir2ir types this `when` by its checked result
        /// (`isDeeplyProperlyExhaustive`). With an `else`, an `else if` chain written as the
        /// `else` result must be deeply exhaustive too; without one, the resolver typed it by its
        /// branches only when it proved it exhaustive.
        deeply_exhaustive: bool,
        /// The function an exhaustive subject `when` without an `else` passes its subject to when no
        /// branch matches (`+NoWhenBranchMatchedExceptionWithMessage`). `None` keeps the plain
        /// `NoWhenBranchMatchedException()` failure, and a `when` that is not exhaustive has none.
        subject_failure: Option<FirRuntimeFunction>,
    },
    Block {
        statements: Box<[FirStatementId]>,
        result: Option<FirExprId>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FirExpr {
    pub origin: OriginId,
    pub ty: ResolvedTy,
    pub kind: FirExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FirLoopHeader {
    While {
        condition: FirExprId,
    },
    DoWhile {
        condition: FirExprId,
    },
    /// `unsigned_compare` is the comparison resolution selected for an unsigned counter.
    Range {
        variable: LocalValueId,
        variable_ty: ResolvedTy,
        counter: FirRangeCounterKind,
        operation: FirRangeOperation,
        start: FirExprId,
        end: FirExprId,
        unsigned_compare: Option<FirRuntimeFunction>,
    },
    /// A counted loop over a progression built by `kotlin.ranges` or held in a value.
    Progression {
        variable: LocalValueId,
        variable_ty: ResolvedTy,
        counter: FirRangeCounterKind,
        source: FirProgressionSource,
        unsigned_compare: Option<FirRuntimeFunction>,
    },
    Iterable {
        variable: LocalValueId,
        element_ty: ResolvedTy,
        variable_ty: ResolvedTy,
        kind: FirBuiltinIterableKind,
        iterable: FirExprId,
    },
    Iterator {
        variable: LocalValueId,
        variable_ty: ResolvedTy,
        iterable: FirExprId,
        iterator_ty: ResolvedTy,
        iterator: Box<FirIteratorCall>,
        has_next: Box<FirIteratorCall>,
        next: Box<FirIteratorCall>,
        /// The `next()` of the iterable's own class, present when the iterable is itself the
        /// iterator: kotlinc then stores the iterable instead of calling `iterator()` and reads
        /// each element through this member (`specializeIteratorIfPossible`).
        receiver_next: Option<Box<FirIteratorCall>>,
    },
    WithIndex(Box<FirWithIndexLoop>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirIteratorReceiver {
    Dispatch,
    Extension,
    MemberExtension { dispatch_receiver: FirReceiver },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirIteratorCall {
    pub target: FirCallTarget,
    pub substitutions: Box<[FirTypeSubstitution]>,
    pub receiver: FirIteratorReceiver,
    /// Checker-selected implicit context operands for this convention call. Iterator protocol
    /// calls have no source value arguments, but their declarations may have context parameters.
    pub context_arguments: Box<[FirIteratorContextArgument]>,
    /// The receiver's conversion to the extension receiver the selected declaration declares. The
    /// protocol call is not specialized per site, so a substituted receiver (`Int` for `T?`)
    /// crosses into the declared type here.
    pub receiver_conversion: Option<FirConversion>,
    /// The not-null check of an enhanced Java result the loop stores (`ArrayList.iterator()`, and
    /// the `next()` of the iterator it returns), named by the protocol call.
    pub result_check: Option<FirPlatformNarrowingId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirIteratorContextArgument {
    /// Final applied type used to specialize a stable module declaration.
    pub parameter_type: ResolvedTy,
    pub receiver: FirReceiver,
}

/// One checked body unit. Its arenas are body-local and are moved as a single value into lowering;
/// parser ids and unresolved types cannot be represented here.
#[derive(Clone, Debug, PartialEq)]
pub struct FirBody {
    owner: BodyOwnerId,
    local_callable: Option<LocalCallableId>,
    /// Stable classifier-like declaration whose lexical code container owns local callable
    /// implementations from this body. Enum-entry member bodies name the entry declaration; enum
    /// construction arguments name the enclosing enum. This is semantic ownership, not a JVM name.
    lexical_class_owner: Option<DeclarationId>,
    /// Number of checked synthetic constructor-prefix values preceding source parameters for this
    /// body. This is published by the frontend because retained defaults may lower before the class
    /// skeleton has received its capture fields; lowering must not recover the offset from IR state.
    constructor_capture_parameter_count: u32,
    /// Number of language-level classifier context parameters in a constructor body. These follow
    /// synthetic local/inner captures but precede source value parameters.
    constructor_context_parameter_count: u32,
    receiver_type: Option<ResolvedTy>,
    result_type: Option<ResolvedTy>,
    /// A lambda body's own inferred result when the selected language level keeps it as the
    /// implementation signature (before 2.4). `result_type` is the caller-facing boundary. Its
    /// absence at current language levels is a checked semantic decision, not missing inference.
    inferred_result_type: Option<ResolvedTy>,
    implicit_return: bool,
    default_fragment: bool,
    property_storage_type: Option<ResolvedTy>,
    property_delegate: Option<FirPropertyDelegatePlan>,
    debug_name: Option<Box<str>>,
    vararg_parameter: Option<FirVarargParameter>,
    source_lambda: Option<FirSourceLambda>,
    /// Checked execution-scope fact; nested callable bodies own their own value.
    pub(super) direct_suspension: bool,
    debug_value_names: HashMap<LocalValueId, Box<str>>,
    /// Calls whose value carries kotlinc's `EnhancedNullability`: a Java result enhanced to not-null
    /// by the declarations it overrides. The checker decides it for every consumer; targets realize it.
    enhanced_results: HashSet<FirExprId>,
    /// Plugin substitutions for the markers in the compiled body each call inlines.
    reified_plugin_markers: HashMap<FirExprId, Box<[FirReifiedPluginMarker]>>,
    /// Loop variables a destructuring `for ((a, b) in xs)` binds: compiler-generated containers
    /// that only the prepended destructuring reads, with no source identity.
    destructuring_loop_containers: HashSet<LocalValueId>,
    /// Operand-snapshot compiler temporaries that lowering may fold when constant.
    foldable_temporaries: HashSet<LocalValueId>,
    /// Line-only source metadata for debug output; see `debug_lines`.
    debug_lines: debug_lines::FirBodyDebugLines,
    /// Naming provenance of each expression the reference compiler realizes as a class of its own
    /// (a callable reference). A naming fact, not a lowering decision.
    generated_class_provenance: HashMap<FirExprId, FirGeneratedClassProvenance>,
    /// Settled naming provenance of each local or anonymous class this body declares, where
    /// resolution changed what the naming walk numbered before it.
    settled_class_names: HashMap<DeclarationId, FirGeneratedClassProvenance>,
    /// Source forms checking normalized away, which metadata's constant-initializer rule reads.
    source_forms: HashMap<FirExprId, FirSourceForm>,
    /// Local-storage blocks originating from postfix `++`/`--`, whose checked shape snapshots the
    /// old value.
    postfix_updates: HashSet<FirExprId>,
    /// Context arguments checking selected from the scope rather than from the call's source
    /// arguments: a read of a context parameter or an implicit receiver, passed where the callee
    /// takes it. An explicit context argument is an ordinary source argument and is not listed.
    implicit_context_arguments: HashSet<FirExprId>,
    /// Explicit context arguments (`receiver().f(context = value())`) the call evaluates after its
    /// extension receiver, as they are written, although they are passed before it. kotlinc does so
    /// since 2.5; earlier releases evaluate a call's operands in the order they are passed.
    receiver_ordered_context_arguments: HashSet<FirExprId>,
    /// Synthetic origin roles carried across lowering without consulting the module origin store.
    synthetic_origins: origins::BodySyntheticOrigins,
    /// This callable's own lifting site, for a lambda or local function body.
    lifting_site: Option<FirLiftingSite>,
    /// A local function's declaration span, for a target diagnostic about its realization.
    declaration_span: Option<crate::diag::Span>,
    /// Target-realized callables declared in this body that have no common FIR body: the accessors
    /// of a local delegated property.
    bodiless_lifting_sites: Vec<FirLiftingSite>,
    /// Target-neutral selected convention plans for local delegated properties declared here.
    local_delegate_plans: Vec<FirLocalDelegatePlan>,
    pub(super) interface_delegate_calls: Vec<super::FirInterfaceDelegateCalls>,
    context_receiver_types: Vec<ResolvedTy>,
    context_parameter_kinds: Vec<crate::types::ContextParameterKind>,
    type_parameters: Box<[FirLocalTypeParameter]>,
    local_annotations: Option<Box<FirLocalFunctionAnnotations>>,
    /// Declaration-owned inline semantics, in physical parameter order. The checker publishes
    /// this once; common lowering copies it without consulting declaration headers or types.
    inline_parameter_modifiers: Vec<crate::types::InlineParameterModifier>,
    inline_expansion_modes: Vec<crate::types::InlineExpansionMode>,
    /// The bound values of the parameters whose inline expansion mode is `Splice`, published as
    /// each parameter is bound. The contract above is in physical order and also lists context
    /// receivers that bind no value, so it does not pair positionally with `parameters`.
    spliced_inline_parameters: Vec<LocalValueId>,
    /// The bound values of the parameters declared `crossinline`. A capture of one of them is a
    /// crossinline capture wherever it is moved, which the target's inline ABI depends on.
    crossinline_parameters: Vec<LocalValueId>,
    parameters: Vec<FirValueParameter>,
    equality_bound_guard: Option<FirEqualityBoundGuard>,
    default_values: Vec<FirDefaultValue>,
    captures: Vec<FirCapture>,
    /// Where the body reads or writes a value of an enclosing body, with what it names (`<this>`
    /// for an enclosing instance), in source order. A capture is one entry however often it is
    /// used; kotlinc's `staticCFunction` diagnostic lists every use.
    capture_uses: Vec<(crate::diag::Span, Box<str>)>,
    capture_declaration_ordinals: Box<[u32]>,
    implicit_receiver_captures: Vec<FirImplicitReceiverCapture>,
    /// The lifted capture parameters' physical order, when it is not the values then the receivers
    /// (see [`capture_parameters`]).
    capture_parameters: Box<[FirCaptureParameter]>,
    sam_conversions: Vec<FirSamConversion>,
    platform_narrowings: Vec<FirPlatformNarrowing>,
    cast_parameter_names: Vec<crate::ir::CastParameterNames>,
    control_targets: Vec<FirControlTarget>,
    expressions: Vec<FirExpr>,
    statements: Vec<FirStatement>,
    roots: Vec<FirStatementId>,
    local_value_count: u32,
    local_callable_count: u32,
    /// Checked nested declarations retained only as part of this inline payload.
    inline_nested_declaration_bodies: Vec<FirBody>,
    /// Local-class closure environments retained with inline/default bodies.
    class_body_contexts: HashMap<DeclarationId, ClassBodyContext>,
}

#[derive(Clone)]
struct LocalCallableCaptureRequirements {
    values: Vec<FirCapture>,
    implicit_receivers: Vec<FirImplicitReceiverCapture>,
}

type LocalCallableCaptureScope = HashMap<LocalCallableId, LocalCallableCaptureRequirements>;

impl FirBody {
    pub fn new(owner: BodyOwnerId) -> Self {
        Self {
            owner,
            local_callable: None,
            lexical_class_owner: None,
            constructor_capture_parameter_count: 0,
            constructor_context_parameter_count: 0,
            receiver_type: None,
            result_type: None,
            inferred_result_type: None,
            implicit_return: false,
            default_fragment: false,
            property_storage_type: None,
            property_delegate: None,
            debug_name: None,
            vararg_parameter: None,
            source_lambda: None,
            direct_suspension: false,
            debug_value_names: HashMap::default(),
            enhanced_results: HashSet::default(),
            reified_plugin_markers: HashMap::default(),
            destructuring_loop_containers: HashSet::default(),
            foldable_temporaries: HashSet::default(),
            debug_lines: Default::default(),
            generated_class_provenance: HashMap::default(),
            settled_class_names: HashMap::default(),
            source_forms: HashMap::default(),
            postfix_updates: HashSet::default(),
            implicit_context_arguments: HashSet::default(),
            receiver_ordered_context_arguments: HashSet::default(),
            synthetic_origins: origins::BodySyntheticOrigins::default(),
            lifting_site: None,
            declaration_span: None,
            bodiless_lifting_sites: Vec::new(),
            local_delegate_plans: Vec::new(),
            interface_delegate_calls: Vec::new(),
            context_receiver_types: Vec::new(),
            context_parameter_kinds: Vec::new(),
            type_parameters: Box::default(),
            local_annotations: None,
            inline_parameter_modifiers: Vec::new(),
            inline_expansion_modes: Vec::new(),
            spliced_inline_parameters: Vec::new(),
            crossinline_parameters: Vec::new(),
            parameters: Vec::new(),
            equality_bound_guard: None,
            default_values: Vec::new(),
            captures: Vec::new(),
            capture_uses: Vec::new(),
            capture_declaration_ordinals: Box::default(),
            implicit_receiver_captures: Vec::new(),
            capture_parameters: Box::default(),
            sam_conversions: Vec::new(),
            platform_narrowings: Vec::new(),
            cast_parameter_names: Vec::new(),
            control_targets: Vec::new(),
            expressions: Vec::new(),
            statements: Vec::new(),
            roots: Vec::new(),
            local_value_count: 0,
            local_callable_count: 0,
            inline_nested_declaration_bodies: Vec::new(),
            class_body_contexts: HashMap::default(),
        }
    }

    pub const fn owner(&self) -> BodyOwnerId {
        self.owner
    }

    pub fn new_local(owner: BodyOwnerId, callable: LocalCallableId) -> Self {
        let mut body = Self::new(owner);
        body.local_callable = Some(callable);
        body
    }

    pub const fn local_callable(&self) -> Option<LocalCallableId> {
        self.local_callable
    }

    pub(crate) fn set_lexical_class_owner(&mut self, owner: Option<DeclarationId>) {
        assert!(
            self.lexical_class_owner.is_none(),
            "a FIR body's lexical class owner may be published only once"
        );
        self.lexical_class_owner = owner;
    }

    pub(crate) const fn lexical_class_owner(&self) -> Option<DeclarationId> {
        self.lexical_class_owner
    }

    pub(crate) fn set_constructor_capture_parameter_count(&mut self, count: u32) {
        assert_eq!(
            self.constructor_capture_parameter_count, 0,
            "constructor capture parameter count may be published only once"
        );
        self.constructor_capture_parameter_count = count;
    }

    pub(crate) const fn constructor_capture_parameter_count(&self) -> u32 {
        self.constructor_capture_parameter_count
    }

    pub(crate) fn set_constructor_context_parameter_count(&mut self, count: u32) {
        assert_eq!(
            self.constructor_context_parameter_count, 0,
            "constructor context parameter count may be published only once"
        );
        self.constructor_context_parameter_count = count;
    }

    pub(crate) const fn constructor_context_parameter_count(&self) -> u32 {
        self.constructor_context_parameter_count
    }

    pub fn set_receiver_type(&mut self, receiver: ResolvedTy) {
        assert!(
            self.receiver_type.replace(receiver).is_none(),
            "a FIR body may publish its receiver type only once"
        );
    }

    pub const fn receiver_type(&self) -> Option<ResolvedTy> {
        self.receiver_type
    }

    pub fn set_result_type(&mut self, result: ResolvedTy) {
        assert!(
            self.result_type.replace(result).is_none(),
            "a FIR body may publish its result type only once"
        );
    }

    pub const fn result_type(&self) -> Option<ResolvedTy> {
        self.result_type
    }

    pub fn set_inferred_result_type(&mut self, result: ResolvedTy) {
        assert!(
            self.inferred_result_type.replace(result).is_none(),
            "a FIR body may publish its language-selected inferred result type only once"
        );
    }

    pub const fn inferred_result_type(&self) -> Option<ResolvedTy> {
        self.inferred_result_type
    }

    pub(crate) fn replace_result_type_with_property_storage(&mut self, storage: ResolvedTy) {
        assert!(
            self.result_type.is_some(),
            "only a declaration-owned property body has a result to replace"
        );
        self.result_type = Some(storage);
    }

    pub fn set_implicit_return(&mut self) {
        assert!(
            !self.implicit_return,
            "a FIR body may select implicit return only once"
        );
        self.implicit_return = true;
    }

    pub const fn has_implicit_return(&self) -> bool {
        self.implicit_return
    }

    /// Mark this body as a signature-owned default-expression fragment. It may attach defaults to
    /// a callable, but cannot supply or replace that callable's ordinary executable body.
    pub fn set_default_fragment(&mut self) {
        assert!(
            !self.default_fragment && self.roots.is_empty(),
            "a default fragment cannot contain ordinary callable roots"
        );
        self.default_fragment = true;
    }

    pub const fn is_default_fragment(&self) -> bool {
        self.default_fragment
    }

    pub fn set_property_storage_type(&mut self, storage: ResolvedTy) {
        assert!(
            self.property_storage_type.replace(storage).is_none(),
            "a FIR property body may publish its storage type only once"
        );
    }

    pub const fn property_storage_type(&self) -> Option<ResolvedTy> {
        self.property_storage_type
    }

    pub fn set_property_delegate(&mut self, plan: FirPropertyDelegatePlan) {
        assert!(
            self.property_delegate.replace(plan).is_none(),
            "a FIR body may publish its delegated-property plan only once"
        );
    }

    pub fn property_delegate(&self) -> Option<&FirPropertyDelegatePlan> {
        self.property_delegate.as_ref()
    }

    pub fn set_debug_name(&mut self, name: impl Into<Box<str>>) {
        assert!(
            self.debug_name.replace(name.into()).is_none(),
            "a FIR body may publish its debug name only once"
        );
    }

    pub fn debug_name(&self) -> Option<&str> {
        self.debug_name.as_deref()
    }

    pub(crate) fn add_local_delegate_plan(&mut self, plan: FirLocalDelegatePlan) {
        self.local_delegate_plans.push(plan);
    }

    pub(crate) fn local_delegate_plans(&self) -> &[FirLocalDelegatePlan] {
        &self.local_delegate_plans
    }

    pub fn mark_source_lambda(&mut self, lambda: FirSourceLambda) {
        assert!(
            self.source_lambda.replace(lambda).is_none(),
            "a FIR body may be marked as a source lambda only once"
        );
    }

    pub const fn source_lambda(&self) -> Option<&FirSourceLambda> {
        self.source_lambda.as_ref()
    }

    pub fn set_debug_value_name(&mut self, value: LocalValueId, name: impl Into<Box<str>>) {
        let previous = self.debug_value_names.insert(value, name.into());
        assert!(
            previous.is_none(),
            "a FIR value may publish its debug name only once"
        );
    }

    pub fn mark_enhanced_result(&mut self, expression: FirExprId) {
        self.enhanced_results.insert(expression);
    }

    pub fn record_reified_plugin_markers(
        &mut self,
        call: FirExprId,
        markers: Box<[FirReifiedPluginMarker]>,
    ) {
        let previous = self.reified_plugin_markers.insert(call, markers);
        assert!(
            previous.is_none(),
            "a call publishes its plugin markers only once"
        );
    }

    pub fn reified_plugin_markers(&self, call: FirExprId) -> &[FirReifiedPluginMarker] {
        self.reified_plugin_markers
            .get(&call)
            .map_or(&[], |markers| markers)
    }

    pub fn is_enhanced_result(&self, expression: FirExprId) -> bool {
        self.enhanced_results.contains(&expression)
    }

    pub fn debug_value_name(&self, value: LocalValueId) -> Option<&str> {
        self.debug_value_names.get(&value).map(Box::as_ref)
    }

    pub(crate) fn mark_destructuring_loop_container(&mut self, value: LocalValueId) {
        self.destructuring_loop_containers.insert(value);
    }

    /// Whether `value` is a destructuring loop's compiler-generated container rather than a named
    /// source variable.
    pub fn is_destructuring_loop_container(&self, value: LocalValueId) -> bool {
        self.destructuring_loop_containers.contains(&value)
    }

    pub fn set_context_receiver_types(&mut self, receivers: Vec<ResolvedTy>) {
        assert!(
            self.context_receiver_types.is_empty(),
            "a FIR body may publish its context receivers only once"
        );
        self.context_receiver_types = receivers;
    }

    pub fn context_receiver_types(&self) -> &[ResolvedTy] {
        &self.context_receiver_types
    }

    pub fn add_parameter(&mut self, parameter: FirValueParameter) {
        self.parameters.push(parameter);
    }

    pub fn parameters(&self) -> &[FirValueParameter] {
        &self.parameters
    }

    pub(crate) fn publish_inline_parameter_contract(
        &mut self,
        modifiers: Vec<crate::types::InlineParameterModifier>,
        modes: Vec<crate::types::InlineExpansionMode>,
    ) {
        assert!(
            self.inline_parameter_modifiers.is_empty() && self.inline_expansion_modes.is_empty(),
            "a FIR body may publish its inline parameter contract only once"
        );
        assert_eq!(
            modifiers.len(),
            modes.len(),
            "inline parameter modifiers and modes are parallel"
        );
        self.inline_parameter_modifiers = modifiers;
        self.inline_expansion_modes = modes;
    }

    pub(crate) fn inline_parameter_contract(
        &self,
    ) -> (
        &[crate::types::InlineParameterModifier],
        &[crate::types::InlineExpansionMode],
    ) {
        (
            &self.inline_parameter_modifiers,
            &self.inline_expansion_modes,
        )
    }

    pub(crate) fn add_spliced_inline_parameter(&mut self, value: LocalValueId) {
        self.spliced_inline_parameters.push(value);
    }

    /// The bound values of this body's `Splice`-mode inline parameters.
    pub(crate) fn spliced_inline_parameters(&self) -> &[LocalValueId] {
        &self.spliced_inline_parameters
    }

    pub(crate) fn add_crossinline_parameter(&mut self, value: LocalValueId) {
        self.crossinline_parameters.push(value);
    }

    /// Whether `value` is the bound value of a parameter this body declares `crossinline`.
    pub(crate) fn is_crossinline_parameter(&self, value: LocalValueId) -> bool {
        self.crossinline_parameters.contains(&value)
    }

    pub fn add_default_value(&mut self, default: FirDefaultValue) {
        assert!(
            !self
                .default_values
                .iter()
                .any(|existing| existing.parameter == default.parameter),
            "a FIR body may define one default expression per parameter"
        );
        self.default_values.push(default);
    }

    pub fn default_values(&self) -> &[FirDefaultValue] {
        &self.default_values
    }

    pub fn add_capture(&mut self, capture: FirCapture) {
        self.merge_capture(capture);
    }

    pub fn captures(&self) -> &[FirCapture] {
        &self.captures
    }

    /// Record one use of a captured value at `span`.
    pub fn add_capture_use(&mut self, span: crate::diag::Span, name: &str) {
        self.capture_uses.push((span, name.into()));
    }

    pub fn capture_uses(&self) -> &[(crate::diag::Span, Box<str>)] {
        &self.capture_uses
    }

    pub fn add_implicit_receiver_capture(&mut self, capture: FirImplicitReceiverCapture) {
        self.merge_implicit_receiver_capture(capture);
    }

    pub fn implicit_receiver_captures(&self) -> &[FirImplicitReceiverCapture] {
        &self.implicit_receiver_captures
    }

    pub fn add_sam_conversion(&mut self, conversion: FirSamConversion) -> FirSamConversionId {
        let id = FirSamConversionId::from_raw(next_id(
            self.sam_conversions.len(),
            "body-local SAM conversions",
        ));
        self.sam_conversions.push(conversion);
        id
    }

    pub fn sam_conversion(&self, id: FirSamConversionId) -> Option<&FirSamConversion> {
        self.sam_conversions.get(id.raw() as usize)
    }

    pub fn add_platform_narrowing(
        &mut self,
        narrowing: FirPlatformNarrowing,
    ) -> FirPlatformNarrowingId {
        let id = FirPlatformNarrowingId::from_raw(next_id(
            self.platform_narrowings.len(),
            "body-local platform narrowings",
        ));
        self.platform_narrowings.push(narrowing);
        id
    }

    pub fn add_cast_parameter_names(
        &mut self,
        names: crate::ir::CastParameterNames,
    ) -> FirCastParameterNamesId {
        let id = FirCastParameterNamesId::from_raw(next_id(
            self.cast_parameter_names.len(),
            "body-local cast parameter names",
        ));
        self.cast_parameter_names.push(names);
        id
    }

    pub fn cast_parameter_names(
        &self,
        id: FirCastParameterNamesId,
    ) -> Option<&crate::ir::CastParameterNames> {
        self.cast_parameter_names.get(id.raw() as usize)
    }

    pub fn platform_narrowing(&self, id: FirPlatformNarrowingId) -> Option<&FirPlatformNarrowing> {
        self.platform_narrowings.get(id.raw() as usize)
    }

    /// The number of narrowings recorded so far, which [`Self::consume_narrowings_at`] reads as
    /// the start of the narrowings one guard records.
    pub fn platform_narrowing_count(&self) -> usize {
        self.platform_narrowings.len()
    }

    /// Record that every narrowing from `start` on guards a value consumed at `site`.
    pub fn consume_narrowings_at(&mut self, start: usize, site: FirPlatformNarrowingSite) {
        for narrowing in &mut self.platform_narrowings[start..] {
            narrowing.site = site;
        }
    }

    /// Finalize the complete capture ABI of every nested callable. A body must forward both values
    /// read by a descendant and values required to invoke/reference a selected lexical callable.
    /// The latter is transitive (`lambda -> local A -> local B -> value`) and local functions may be
    /// mutually recursive, so monotonically close the finite capture sets to a fixed point.
    pub fn finalize_capture_forwarding(&mut self) {
        loop {
            let mut scopes = Vec::new();
            if !self.finalize_capture_forwarding_pass(&mut scopes) {
                break;
            }
        }
        self.normalize_shared_capture_cells();
    }

    /// Give every closure over one lexical value the same storage ABI. A captured `var`, or a write
    /// in any sibling/descendant closure, makes that value a shared cell for all of them; otherwise
    /// one closure can accept the holder while another declares the holder's payload type for the
    /// same runtime capture slot.
    fn normalize_shared_capture_cells(&mut self) {
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.normalize_shared_capture_cells();
            }
        }
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                body.normalize_shared_capture_cells();
            }
        }

        let mut shared = crate::fx_hash::HashSet::default();
        shared.extend(
            self.statements
                .iter()
                .filter_map(|statement| match &statement.kind {
                    FirStatementKind::Local {
                        target,
                        mutable: true,
                        ..
                    } => Some(*target),
                    _ => None,
                }),
        );
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                body.collect_shared_captures_targeting_ancestor(0, &mut shared);
            }
        }
        for expression in &self.expressions {
            if let FirExprKind::Lambda { body, .. } = &expression.kind {
                body.collect_shared_captures_targeting_ancestor(0, &mut shared);
            }
        }
        if shared.is_empty() {
            return;
        }
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.upgrade_captures_targeting_ancestor(0, &shared);
            }
        }
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                body.upgrade_captures_targeting_ancestor(0, &shared);
            }
        }
    }

    fn collect_shared_captures_targeting_ancestor(
        &self,
        ancestor_depth: u32,
        shared: &mut crate::fx_hash::HashSet<LocalValueId>,
    ) {
        shared.extend(self.captures.iter().filter_map(|capture| {
            (capture.enclosing_depth == ancestor_depth && capture.shared_cell)
                .then_some(capture.source)
                .and_then(FirCaptureSource::value)
        }));
        let nested_depth = ancestor_depth
            .checked_add(1)
            .expect("too many nested capture bodies");
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                body.collect_shared_captures_targeting_ancestor(nested_depth, shared);
            }
        }
        for expression in &self.expressions {
            if let FirExprKind::Lambda { body, .. } = &expression.kind {
                body.collect_shared_captures_targeting_ancestor(nested_depth, shared);
            }
        }
    }

    fn upgrade_captures_targeting_ancestor(
        &mut self,
        ancestor_depth: u32,
        shared: &crate::fx_hash::HashSet<LocalValueId>,
    ) {
        for capture in &mut self.captures {
            if capture.enclosing_depth == ancestor_depth
                && capture
                    .source
                    .value()
                    .is_some_and(|source| shared.contains(&source))
            {
                capture.shared_cell = true;
            }
        }
        let nested_depth = ancestor_depth
            .checked_add(1)
            .expect("too many nested capture bodies");
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.upgrade_captures_targeting_ancestor(nested_depth, shared);
            }
        }
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                body.upgrade_captures_targeting_ancestor(nested_depth, shared);
            }
        }
    }

    fn finalize_capture_forwarding_pass(
        &mut self,
        scopes: &mut Vec<LocalCallableCaptureScope>,
    ) -> bool {
        scopes.push(self.local_callable_capture_scope());
        let mut changed = false;

        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                changed |= body.finalize_capture_forwarding_pass(scopes);
            }
        }
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                changed |= body.finalize_capture_forwarding_pass(scopes);
            }
        }

        let mut callable_values = Vec::new();
        let mut callable_receivers = Vec::new();
        for expression in &self.expressions {
            let target = match &expression.kind {
                FirExprKind::LocalCall { target, .. }
                | FirExprKind::LocalCallableReference { target, .. } => target,
                _ => continue,
            };
            let Some(scope) = scopes
                .len()
                .checked_sub(target.body_depth as usize + 1)
                .and_then(|index| scopes.get(index))
            else {
                continue;
            };
            let Some(requirements) = scope.get(&target.callable) else {
                continue;
            };
            callable_values.extend(requirements.values.iter().filter_map(|capture| {
                target
                    .body_depth
                    .checked_add(capture.enclosing_depth)?
                    .checked_sub(1)
                    .map(|enclosing_depth| FirCapture {
                        enclosing_depth,
                        ..*capture
                    })
            }));
            callable_receivers.extend(requirements.implicit_receivers.iter().filter_map(
                |capture| {
                    target
                        .body_depth
                        .checked_add(capture.enclosing_depth)?
                        .checked_sub(1)
                        .map(|enclosing_depth| FirImplicitReceiverCapture {
                            enclosing_depth,
                            ..capture.clone()
                        })
                },
            ));
        }
        for capture in callable_values {
            changed |= self.merge_capture(capture);
        }
        for capture in callable_receivers {
            changed |= self.merge_implicit_receiver_capture(capture);
        }

        let mut forwarded = Vec::new();
        let mut collect = |nested: &FirBody| {
            forwarded.extend(
                nested
                    .captures()
                    .iter()
                    .filter(|capture| capture.enclosing_depth > 0)
                    .map(|capture| FirCapture {
                        origin: capture.origin,
                        enclosing_depth: capture.enclosing_depth - 1,
                        source: capture.source,
                        ty: capture.ty,
                        shared_cell: capture.shared_cell,
                    }),
            );
        };
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                collect(body);
            }
        }
        for expression in &self.expressions {
            if let FirExprKind::Lambda { body, .. } = &expression.kind {
                collect(body);
            }
        }
        for capture in forwarded {
            changed |= self.merge_capture(capture);
        }
        let mut forwarded_receivers = Vec::new();
        let mut collect_receivers = |nested: &FirBody| {
            forwarded_receivers.extend(
                nested
                    .implicit_receiver_captures()
                    .iter()
                    .filter(|capture| capture.enclosing_depth > 0)
                    .map(|capture| FirImplicitReceiverCapture {
                        enclosing_depth: capture.enclosing_depth - 1,
                        ..capture.clone()
                    }),
            );
        };
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                collect_receivers(body);
            }
        }
        for expression in &self.expressions {
            if let FirExprKind::Lambda { body, .. } = &expression.kind {
                collect_receivers(body);
            }
        }
        for capture in forwarded_receivers {
            changed |= self.merge_implicit_receiver_capture(capture);
        }

        scopes.pop();
        changed
    }

    fn local_callable_capture_scope(&self) -> LocalCallableCaptureScope {
        let mut scope = HashMap::default();
        for statement in &self.statements {
            let FirStatementKind::LocalFunction { callable, body, .. } = &statement.kind else {
                continue;
            };
            let previous = scope.insert(
                *callable,
                LocalCallableCaptureRequirements {
                    values: body.captures.clone(),
                    implicit_receivers: body.implicit_receiver_captures.clone(),
                },
            );
            debug_assert!(
                previous.is_none(),
                "a local callable is declared once per body"
            );
        }
        for expression in &self.expressions {
            let FirExprKind::Lambda { callable, body, .. } = &expression.kind else {
                continue;
            };
            let previous = scope.insert(
                *callable,
                LocalCallableCaptureRequirements {
                    values: body.captures.clone(),
                    implicit_receivers: body.implicit_receiver_captures.clone(),
                },
            );
            debug_assert!(
                previous.is_none(),
                "a local callable is declared once per body"
            );
        }
        scope
    }

    fn merge_capture(&mut self, capture: FirCapture) -> bool {
        if let Some(existing) = self.captures.iter_mut().find(|existing| {
            existing.enclosing_depth == capture.enclosing_depth && existing.source == capture.source
        }) {
            let changed = capture.shared_cell && !existing.shared_cell;
            existing.shared_cell |= capture.shared_cell;
            changed
        } else {
            self.captures.push(capture);
            true
        }
    }

    fn merge_implicit_receiver_capture(&mut self, capture: FirImplicitReceiverCapture) -> bool {
        if let Some(existing) = self.implicit_receiver_captures.iter().find(|existing| {
            existing.enclosing_depth == capture.enclosing_depth
                && existing.current == capture.current
                && existing.depth == capture.depth
                && existing.path == capture.path
        }) {
            debug_assert_eq!(existing.receiver, capture.receiver);
            false
        } else {
            self.implicit_receiver_captures.push(capture);
            true
        }
    }

    pub fn add_control_target(&mut self, target: FirControlTarget) -> ControlTargetId {
        let id =
            ControlTargetId::from_raw(next_id(self.control_targets.len(), "FIR control targets"));
        self.control_targets.push(target);
        id
    }

    pub fn control_target(&self, target: ControlTargetId) -> Option<FirControlTarget> {
        self.control_targets.get(target.raw() as usize).copied()
    }

    pub fn add_expr(&mut self, expression: FirExpr) -> FirExprId {
        let id = FirExprId::from_raw(next_id(self.expressions.len(), "FIR expressions"));
        self.expressions.push(expression);
        self.debug_lines.add_expression();
        id
    }

    pub(crate) fn record_postfix_update(&mut self, block: FirExprId) {
        self.postfix_updates.insert(block);
    }

    pub(crate) fn is_postfix_update(&self, block: FirExprId) -> bool {
        self.postfix_updates.contains(&block)
    }

    pub(crate) fn record_implicit_context_argument(&mut self, value: FirExprId) {
        self.implicit_context_arguments.insert(value);
    }

    pub(crate) fn is_implicit_context_argument(&self, value: FirExprId) -> bool {
        self.implicit_context_arguments.contains(&value)
    }

    pub(crate) fn record_receiver_ordered_context_argument(&mut self, value: FirExprId) {
        self.receiver_ordered_context_arguments.insert(value);
    }

    pub(crate) fn is_receiver_ordered_context_argument(&self, value: FirExprId) -> bool {
        self.receiver_ordered_context_arguments.contains(&value)
    }

    pub(crate) fn set_generated_class_provenance(
        &mut self,
        expression: FirExprId,
        provenance: FirGeneratedClassProvenance,
    ) {
        self.generated_class_provenance
            .insert(expression, provenance);
    }

    pub fn generated_class_provenance(
        &self,
        expression: FirExprId,
    ) -> Option<&FirGeneratedClassProvenance> {
        self.generated_class_provenance.get(&expression)
    }

    pub(crate) fn set_settled_class_name(
        &mut self,
        class: DeclarationId,
        provenance: FirGeneratedClassProvenance,
    ) {
        self.settled_class_names.insert(class, provenance);
    }

    /// The settled naming provenance of local or anonymous class `class`, when it replaces the one
    /// published with the class's declaration.
    pub fn settled_class_name(&self, class: DeclarationId) -> Option<&FirGeneratedClassProvenance> {
        self.settled_class_names.get(&class)
    }

    pub fn expr(&self, id: FirExprId) -> Option<&FirExpr> {
        self.expressions.get(id.raw() as usize)
    }

    pub(crate) fn expr_mut(&mut self, id: FirExprId) -> Option<&mut FirExpr> {
        self.expressions.get_mut(id.raw() as usize)
    }

    /// The superclass operands this anonymous constructor takes from its construction site. Each
    /// one is a constructor parameter that no source value names.
    pub(crate) fn forwarded_super_argument_count(&self) -> u32 {
        let slots = self
            .expressions
            .iter()
            .filter_map(|expression| match expression.kind {
                FirExprKind::ForwardedSuperArgument { slot } => Some(slot),
                _ => None,
            });
        let distinct = slots.collect::<std::collections::BTreeSet<_>>();
        u32::try_from(distinct.len()).expect("too many forwarded super arguments")
    }

    pub fn expression_count(&self) -> usize {
        self.expressions.len()
    }

    pub fn add_statement(&mut self, statement: FirStatement) -> FirStatementId {
        let id = FirStatementId::from_raw(next_id(self.statements.len(), "FIR statements"));
        self.statements.push(statement);
        self.debug_lines.add_statement();
        id
    }

    pub fn statement(&self, id: FirStatementId) -> Option<&FirStatement> {
        self.statements.get(id.raw() as usize)
    }

    pub fn statement_count(&self) -> usize {
        self.statements.len()
    }

    pub fn push_root(&mut self, statement: FirStatementId) {
        assert!(
            self.statement(statement).is_some(),
            "a FIR body root must belong to that body"
        );
        self.roots.push(statement);
    }

    pub fn roots(&self) -> &[FirStatementId] {
        &self.roots
    }

    pub fn allocate_local_value(&mut self) -> LocalValueId {
        let value = LocalValueId::from_raw(self.local_value_count);
        self.local_value_count = self
            .local_value_count
            .checked_add(1)
            .expect("too many body-local FIR values");
        value
    }

    pub const fn local_value_count(&self) -> u32 {
        self.local_value_count
    }

    pub(crate) fn attach_inline_nested_declaration_body(&mut self, body: FirBody) {
        assert_ne!(
            self.owner, body.owner,
            "an inline declaration payload cannot contain its root body twice"
        );
        assert!(
            self.inline_nested_declaration_bodies
                .iter()
                .all(|nested| nested.owner != body.owner),
            "an inline payload may retain one checked body per nested declaration"
        );
        self.inline_nested_declaration_bodies.push(body);
    }

    pub(crate) fn inline_nested_declaration_bodies(&self) -> &[FirBody] {
        &self.inline_nested_declaration_bodies
    }

    pub(crate) fn collect_inline_local_declarations(
        &self,
        declarations: &mut crate::fx_hash::HashSet<DeclarationId>,
    ) {
        for statement in &self.statements {
            match &statement.kind {
                FirStatementKind::LocalDeclaration { declaration, .. } => {
                    declarations.insert(*declaration);
                }
                FirStatementKind::LocalFunction { body, .. } => {
                    body.collect_inline_local_declarations(declarations);
                }
                _ => {}
            }
        }
        for expression in &self.expressions {
            match &expression.kind {
                FirExprKind::AnonymousObject(object) => {
                    declarations.insert(object.declaration);
                }
                FirExprKind::Lambda { body, .. } => {
                    body.collect_inline_local_declarations(declarations);
                }
                _ => {}
            }
        }
        for body in &self.inline_nested_declaration_bodies {
            body.collect_inline_local_declarations(declarations);
        }
    }

    pub(crate) fn collect_referenced_module_callables(
        &self,
        callables: &mut crate::fx_hash::HashSet<CallableId>,
    ) {
        if let Some(plan) = &self.property_delegate {
            for call in plan
                .provide_delegate
                .iter()
                .chain(std::iter::once(&plan.get_value))
                .chain(plan.set_value.iter())
            {
                if let Some(callable) = call.target.module() {
                    callables.insert(callable);
                }
            }
        }
        // A local delegated-property convention is a selected semantic call even though its use
        // is represented by `LocalDelegateAccess`, not by an expression-level `FirCall`. Retained
        // inline bodies must publish these dependencies before their accessor plans are lowered in
        // another source; otherwise a selected inline convention has no common-IR template there.
        for plan in &self.local_delegate_plans {
            for call in std::iter::once(&plan.get_value).chain(plan.set_value.iter()) {
                if let Some(callable) = call.target.module() {
                    callables.insert(callable);
                }
            }
        }
        for expression in &self.expressions {
            match &expression.kind {
                FirExprKind::Call(call)
                | FirExprKind::ComparisonCall { call, .. }
                | FirExprKind::ContainmentCall { call, .. } => {
                    if let Some(callable) = call.target.module() {
                        callables.insert(callable);
                    }
                }
                FirExprKind::ConstructorCall(call) => {
                    if let FirConstructorTarget::Module {
                        declaration: callable,
                        ..
                    } = call.target
                    {
                        callables.insert(callable);
                    }
                }
                FirExprKind::CallableReference { target, .. } => {
                    if let Some(callable) = target.module() {
                        callables.insert(callable);
                    }
                }
                FirExprKind::PropertyRead { target, .. }
                | FirExprKind::PropertyWrite { target, .. } => {
                    if let Some(splice) = target.inline_splice() {
                        callables.insert(splice.callable);
                    }
                }
                FirExprKind::PropertyReference {
                    target:
                        FirPropertyReferenceTarget::SpecializedModule {
                            getter_inline_splice: Some(splice),
                            ..
                        },
                    ..
                } => {
                    callables.insert(splice.callable);
                }
                FirExprKind::Lambda { body, .. } => {
                    body.collect_referenced_module_callables(callables);
                }
                _ => {}
            }
        }
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                body.collect_referenced_module_callables(callables);
            }
        }
        for body in &self.inline_nested_declaration_bodies {
            body.collect_referenced_module_callables(callables);
        }
    }

    pub fn allocate_local_callable(&mut self) -> LocalCallableId {
        let callable = LocalCallableId::from_raw(self.local_callable_count);
        self.local_callable_count = self
            .local_callable_count
            .checked_add(1)
            .expect("too many body-local FIR callables");
        callable
    }

    pub(crate) fn record_class_body_context(
        &mut self,
        declaration: DeclarationId,
        context: ClassBodyContext,
    ) {
        self.class_body_contexts
            .entry(declaration)
            .or_default()
            .merge(context);
    }

    pub(crate) fn owns_class_body_context(&self, declaration: DeclarationId) -> bool {
        self.class_body_contexts.contains_key(&declaration)
    }

    pub(crate) fn collect_class_body_contexts(
        &self,
        contexts: &mut HashMap<DeclarationId, ClassBodyContext>,
    ) {
        for (declaration, context) in &self.class_body_contexts {
            contexts
                .entry(*declaration)
                .or_default()
                .merge(context.clone());
        }
        for statement in &self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &statement.kind {
                body.collect_class_body_contexts(contexts);
            }
        }
        for expression in &self.expressions {
            if let FirExprKind::Lambda { body, .. } = &expression.kind {
                body.collect_class_body_contexts(contexts);
            }
        }
        for body in &self.inline_nested_declaration_bodies {
            body.collect_class_body_contexts(contexts);
        }
    }

    pub fn storage_payload_bytes(&self) -> usize {
        self.parameters.len() * std::mem::size_of::<FirValueParameter>()
            + self.inline_parameter_modifiers.len()
                * std::mem::size_of::<crate::types::InlineParameterModifier>()
            + self.inline_expansion_modes.len()
                * std::mem::size_of::<crate::types::InlineExpansionMode>()
            + self.spliced_inline_parameters.len() * std::mem::size_of::<LocalValueId>()
            + self.crossinline_parameters.len() * std::mem::size_of::<LocalValueId>()
            + self
                .property_delegate
                .as_ref()
                .map_or(0, |_| std::mem::size_of::<FirPropertyDelegatePlan>())
            + self.local_delegate_plans.len() * std::mem::size_of::<FirLocalDelegatePlan>()
            + self
                .local_delegate_plans
                .iter()
                .map(|plan| {
                    plan.storage_name.len()
                        + plan.accessor_sites.len() * std::mem::size_of::<FirLiftingSite>()
                        + plan
                            .get_value_dispatch
                            .as_ref()
                            .map_or(0, FirLocalDelegateDispatchParameter::storage_payload_bytes)
                        + plan
                            .set_value_dispatch
                            .as_ref()
                            .map_or(0, FirLocalDelegateDispatchParameter::storage_payload_bytes)
                })
                .sum::<usize>()
            + self
                .property_storage_type
                .map_or(0, |_| std::mem::size_of::<ResolvedTy>())
            + self.debug_name.as_deref().map_or(0, str::len)
            + self
                .source_lambda
                .as_ref()
                .map_or(0, FirSourceLambda::text_bytes)
            + self
                .debug_value_names
                .values()
                .map(|name| std::mem::size_of::<LocalValueId>() + name.len())
                .sum::<usize>()
            + self.destructuring_loop_containers.len() * std::mem::size_of::<LocalValueId>()
            + self.foldable_temporaries.len() * std::mem::size_of::<LocalValueId>()
            + self.enhanced_results.len() * std::mem::size_of::<FirExprId>()
            + self
                .reified_plugin_markers
                .values()
                .map(|markers| markers.len() * std::mem::size_of::<FirReifiedPluginMarker>())
                .sum::<usize>()
            + self.debug_lines.payload_bytes()
            + self.default_values.len() * std::mem::size_of::<FirDefaultValue>()
            + self.context_receiver_types.len() * std::mem::size_of::<ResolvedTy>()
            + self.type_parameter_payload_bytes()
            + self.local_annotations_payload_bytes()
            + self.captures.len() * std::mem::size_of::<FirCapture>()
            + self.capture_declaration_ordinals.len() * std::mem::size_of::<u32>()
            + self.capture_parameters.len() * std::mem::size_of::<FirCaptureParameter>()
            + self.implicit_receiver_captures.len()
                * std::mem::size_of::<FirImplicitReceiverCapture>()
            + self
                .implicit_receiver_captures
                .iter()
                .map(FirImplicitReceiverCapture::storage_payload_bytes)
                .sum::<usize>()
            + self.sam_conversions.len() * std::mem::size_of::<FirSamConversion>()
            + self
                .sam_conversions
                .iter()
                .map(|conversion| {
                    conversion.method.len()
                        + conversion.parameters.len() * std::mem::size_of::<ResolvedTy>()
                        + conversion.declared_parameters.len() * std::mem::size_of::<ResolvedTy>()
                        + conversion
                            .dispatch_methods
                            .iter()
                            .chain(conversion.default_methods.iter())
                            .map(|frame| {
                                std::mem::size_of::<FirSamMethodFrame>()
                                    + frame.parameters.len() * std::mem::size_of::<ResolvedTy>()
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self.cast_parameter_names.len() * std::mem::size_of::<crate::ir::CastParameterNames>()
            + self.platform_narrowings.len() * std::mem::size_of::<FirPlatformNarrowing>()
            + self
                .platform_narrowings
                .iter()
                .map(|narrowing| {
                    narrowing
                        .message
                        .as_ref()
                        .map_or(0, |message| message.len())
                })
                .sum::<usize>()
            + self.control_targets.len() * std::mem::size_of::<FirControlTarget>()
            + self.expressions.len() * std::mem::size_of::<FirExpr>()
            + self
                .expressions
                .iter()
                .map(|expression| expression.kind.storage_payload_bytes())
                .sum::<usize>()
            + self.statements.len() * std::mem::size_of::<FirStatement>()
            + self
                .statements
                .iter()
                .map(|statement| match &statement.kind {
                    FirStatementKind::Destructure { entries, .. } => {
                        entries.len() * std::mem::size_of::<FirDestructureEntry>()
                    }
                    FirStatementKind::Local { .. }
                    | FirStatementKind::Expression(_)
                    | FirStatementKind::Loop { .. }
                    | FirStatementKind::InterfaceDelegationInitializer { .. }
                    | FirStatementKind::LocalTypeAlias => 0,
                    FirStatementKind::LocalDeclaration {
                        captures,
                        capture_order,
                        ..
                    } => {
                        captures.len() * std::mem::size_of::<FirLocalClassCapture>()
                            + std::mem::size_of_val(capture_order.as_ref())
                            + captures
                                .iter()
                                .map(FirLocalClassCapture::storage_payload_bytes)
                                .sum::<usize>()
                    }
                    FirStatementKind::ConstructorDelegation(call) => call.storage_payload_bytes(),
                    FirStatementKind::LocalFunction { body, .. } => {
                        std::mem::size_of::<FirBody>() + body.storage_payload_bytes()
                    }
                })
                .sum::<usize>()
            + self.roots.len() * std::mem::size_of::<FirStatementId>()
            + self.inline_nested_declaration_bodies.len() * std::mem::size_of::<FirBody>()
            + self
                .inline_nested_declaration_bodies
                .iter()
                .map(FirBody::storage_payload_bytes)
                .sum::<usize>()
            + self.class_body_contexts.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<ClassBodyContext>())
            + self
                .class_body_contexts
                .values()
                .map(|context| {
                    context.values.len()
                        * (std::mem::size_of::<String>()
                            + std::mem::size_of::<ClassCaptureBinding>())
                        + context.capture_values.len()
                            * (std::mem::size_of::<String>()
                                + std::mem::size_of::<ClassCaptureBinding>())
                        + context
                            .capture_values
                            .iter()
                            .map(|(name, _)| name.capacity())
                            .sum::<usize>()
                        + context.delegates.len()
                            * (std::mem::size_of::<String>()
                                + std::mem::size_of::<LocalDelegateBinding>())
                        + context.callables.len()
                            * (std::mem::size_of::<BodyLocalCallableDeclarationId>()
                                + std::mem::size_of::<(u32, LocalCallableId)>())
                        + context.receivers.len() * std::mem::size_of::<ClassCaptureBinding>()
                })
                .sum::<usize>()
    }
}
