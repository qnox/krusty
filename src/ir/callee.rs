//! The target of a call: which declaration an `IrExpr::Call` invokes and how it is dispatched.

use crate::libraries::InlineKind;
use crate::types::{Ty, TypeName};

use super::{FunId, IrCheckedSubstitution, IrIntrinsic};

/// The source operator a convention call was written as (kotlinc's `IrStatementOrigin`). Lowerings
/// kotlinc keys on the operator form read it; an explicit call of the same declaration has none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrCallOperator {
    /// The `compareTo` call a relational operator (`a < b`) selected, as
    /// [`IrIntrinsic::PrimitiveCompare`]'s flag says of a primitive one (`LT`, `GT`, `LTEQ`,
    /// `GTEQ`).
    Relational,
    /// The `contains` call `x in r` or `x !in r` selected (`IN`, `NOT_IN`). The negation of `!in`
    /// is a node of its own.
    In,
}

/// The forwarder of a delegating class a member call is bound to, by its applied signature. The
/// class delegates the interface that declares the member (`class Storage : MutableMap<..> by
/// delegate`), so kotlinc calls the class's own forwarder, signed with the delegation's applied
/// types, and not the interface's member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrDelegatedForwarder {
    pub parameters: Box<[Ty]>,
    pub result: Ty,
}

/// The target of an `IrExpr::Call`. `Local` references a function defined in this IR file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callee {
    Local {
        function: FunId,
        type_arguments: Box<[Ty]>,
    },
    /// A static method defined on a class in this IR file. Unlike [`Callee::Local`], whose owner is
    /// the file facade, this carries the declaring class explicitly. The `FunId` keeps the call tied
    /// to the function's semantic parameter/return types through backend ABI transformations.
    ClassStatic {
        owner: TypeName,
        function: FunId,
    },
    /// A checked call to a static source function with omitted semantic parameters. The argument
    /// vector contains only supplied values in declaration order; defaults names omitted ordinals.
    /// A backend chooses its own default-argument calling convention.
    ClassStaticWithDefaults {
        owner: TypeName,
        function: FunId,
        defaults: Box<[u32]>,
    },
    /// `$default` companion of a static function owned by a class in this IR file.
    ClassStaticDefault {
        owner: TypeName,
        function: FunId,
    },
    /// The `$default` synthetic of a same-file top-level function/extension (`FunId`) — emitted as
    /// `invokestatic <facade>.<name>$default(realparams, int mask, Object marker)ret`. Like `Local` the
    /// facade is resolved at emit (`self.facade`); the descriptor appends the trailing `I` mask +
    /// `Object` marker to the real function's parameters. Used when a call omits a (possibly non-const)
    /// defaulted argument, mirroring kotlinc's default-argument ABI.
    LocalDefault(FunId),
    /// A checked call to a source function in this IR file with omitted semantic parameters.
    /// The argument vector contains only supplied values in declaration order.
    LocalWithDefaults {
        function: FunId,
        defaults: Box<[u32]>,
        type_arguments: Box<[Ty]>,
    },
    Intrinsic {
        operation: IrIntrinsic,
        ret: Ty,
    },
    /// A top-level function defined in ANOTHER source file of the same multi-file compilation —
    /// `invokestatic <facade>.<name>(params)ret`. Carries the signature as backend-agnostic `Ty`s
    /// (the JVM backend builds the descriptor), so common lowering never needs JVM descriptors. Distinct
    /// from `Local` (same IrFile, by index) and `Static` (a resolved classpath/library method).
    CrossFile {
        facade: TypeName,
        name: String,
        params: Vec<Ty>,
        ret: Ty,
        /// Exact current-module declaration that produced this realized cross-file edge.
        module_target: Option<crate::fir::CallableId>,
        /// Whether this edge invokes the declaration's default-argument synthetic. Kept separate
        /// from the JVM spelling so representation passes never infer semantics from `$default`.
        module_default_call: bool,
    },
    /// A top-level callable in another source unit of the current module. The stable target is
    /// backend-neutral; a module realization pass maps its declaring [`SourceFileId`](crate::fir::SourceFileId)
    /// to the target's physical file container without repeating semantic selection.
    Module {
        target: crate::fir::CallableId,
        name: String,
        params: Vec<Ty>,
        ret: Ty,
    },
    /// A checked same-module call with omitted semantic parameters. Unlike Module, this form
    /// contains no target ABI masks, marker parameter, synthetic name, or placeholder values.
    /// The argument vector contains supplied values in declaration order; defaults identifies holes.
    ModuleWithDefaults {
        target: crate::fir::CallableId,
        default_provider: crate::fir::ResolvedFunctionOverrideTarget,
        name: String,
        params: Vec<Ty>,
        ret: Ty,
        defaults: Box<[u32]>,
        /// Semantic dispatch-receiver type for a member default call. It remains separate from the
        /// declared parameter list and is transformed before a backend places that receiver in its
        /// physical default-call convention.
        dispatch_receiver_ty: Option<Ty>,
        /// Checked position of an extension receiver in params. A backend that numbers default
        /// masks independently from the receiver consumes this fact directly.
        extension_receiver_parameter: Option<u32>,
    },
    /// The default-argument entry of a callable in another source unit of the current
    /// module, published by the file that declares `target` under the identity of `provider`, the
    /// declaration whose defaults it evaluates. The argument vector holds the whole parameter
    /// frame of `params`, with an [`IrExpr::AbsentArgument`](super::IrExpr::AbsentArgument) for
    /// each omitted parameter, followed by the omission mask words. A member's checked receiver
    /// precedes that frame. A backend maps the identity to
    /// its physical entry; it does not rebuild the masks or the frame.
    ModuleDefaultEntry {
        target: crate::fir::CallableId,
        provider: crate::fir::CallableId,
        params: Vec<Ty>,
        ret: Ty,
        /// An instance entry takes this checked receiver before the semantic parameter frame.
        /// Omission masks continue to number only `params`, excluding this receiver.
        dispatch_receiver_ty: Option<Ty>,
        /// The continuation a suspend entry takes after its masks, once continuation passing has
        /// appended it to the call. `params` keeps the declaration's own frame, which the masks
        /// number.
        continuation: Option<Ty>,
    },
    /// The default-argument entry of a constructor of a class another source unit of the current
    /// module declares, published by that file under the checked constructor declaration
    /// `constructor`. The entry answers the new instance. The argument vector holds an inner
    /// class's enclosing instance, of type `outer`, then the whole parameter frame of `params`,
    /// with an [`IrExpr::AbsentArgument`](super::IrExpr::AbsentArgument) for each omitted
    /// parameter, followed by the omission mask words. A backend maps the identity to its physical
    /// entry; it does not rebuild the masks or the frame.
    ModuleConstructorDefaultEntry {
        constructor: crate::fir::DeclarationId,
        outer: Option<Ty>,
        params: Vec<Ty>,
        ret: Ty,
    },
    /// A compiler-generated entry published by another dependency support unit, linked through
    /// `crate::backend::instance_links::InstanceEntry::DependencySupport`.
    DependencySupportEntry {
        entry: DependencySupportEntry,
        params: Vec<Ty>,
        ret: Ty,
    },
    /// A dependency callable selected by the frontend. The opaque declaration identity is realized
    /// by the target provider after common lowering; semantic parameters/results remain available to
    /// backend-neutral passes without exposing an owner or descriptor.
    External {
        target: crate::fir::ExternalCallableId,
        /// Dependency declaration that supplies inherited defaults for this selected target.
        /// Present only as an opaque checked identity; a backend owns its physical realization.
        default_provider: Option<crate::fir::ExternalCallableId>,
        params: Vec<Ty>,
        ret: Ty,
        /// Final checked type substitutions, keyed by the provider-owned declaration parameter.
        /// A target backend may translate the stable ordinal to its physical metadata name; no
        /// common-IR consumer performs lookup or inference from these values.
        substitutions: Vec<IrCheckedSubstitution>,
        /// Final semantic parameter ordinals omitted at the source call site. A target backend uses
        /// its provider-owned default bridge; common lowering never reconstructs that ABI.
        defaults: Vec<u32>,
        /// Checked position of a member-extension receiver in `params`/`args`. Default-mask
        /// ordinals exclude this receiver; target realization consumes this exact semantic fact
        /// instead of inferring source shape from a physical provider descriptor.
        extension_receiver_parameter: Option<u32>,
        /// The source operator this convention call was written as, which kotlinc's IR gives the
        /// call as its statement origin; `None` for a call written as one.
        operator: Option<IrCallOperator>,
        /// The delegating class's forwarder the checker bound this member call to, when the call
        /// dispatches on a class that delegates the interface declaring the member.
        delegated_forwarder: Option<Box<IrDelegatedForwarder>>,
    },
    /// A resolved classpath static method — `invokestatic owner.name:descriptor`. Used for stdlib
    /// extension/top-level functions resolved from the classpath (`StringsKt.repeat`, `RangesKt.until`),
    /// carrying the exact JVM descriptor so no name is hardcoded in the backend.
    /// `inline` carries the callee's inline-ness in one field (was `inline` + `must_inline`):
    /// [`InlineKind::CanInline`] => a Kotlin `inline` function whose compiled body the JVM backend may
    /// splice here instead of emitting the `invokestatic`; [`InlineKind::MustInline`] => a NON-PUBLIC
    /// `@InlineOnly` callee (`require`/`check`/`error`) with no legal `invokestatic` fallback, so the
    /// backend MUST splice the body (a body it can't splice — e.g. branchy on a non-empty operand stack —
    /// skips the whole file, never miscompiled).
    Static {
        owner: TypeName,
        name: String,
        descriptor: String,
        inline: InlineKind,
    },
    /// An instance method (or property accessor) — `invokevirtual`/`invokeinterface owner.name(sig)` on
    /// the `dispatch_receiver`; `interface` ⇒ `invokeinterface`. `owner` is the receiver's static type.
    /// The SOLE virtual-dispatch callee (classpath, same-file, and sibling-file all unified — no
    /// cp/module/local split). The descriptor comes from ONE source, like [`IrExpr::New`]:
    /// - `params: Some((param_tys, ret))` — a user method (typically sibling-file) whose descriptor the
    ///   JVM backend builds from `Ty`s, and whose value-class name-mangle/erasure the pass applies.
    /// - else `descriptor` — a verbatim JVM descriptor (classpath, or an already-resolved same-file form).
    Virtual {
        owner: TypeName,
        name: String,
        descriptor: String,
        params: Option<(Vec<Ty>, Ty)>,
        interface: bool,
        /// Exact current-module declaration the checker selected, when the call names one.
        module_target: Option<crate::fir::CallableId>,
        /// The member this call dispatches to, as the frontend selected it. Every virtual call
        /// that common lowering and the shared backend passes build names it, so a backend finds
        /// the dispatch slot by identity, never by `name` and `params`. Only a call a target
        /// backend or a compiler plugin synthesizes for its own realization leaves it unset.
        target: Option<IrVirtualTarget>,
    },
    /// A non-virtual instance call — `invokespecial owner.name:descriptor` on the `dispatch_receiver`.
    /// Used for `super.method(…)`, which dispatches through the source-level super qualifier directly
    /// (skipping the receiver's override). `owner` is that qualifier unless JVM realization must name
    /// a class declaration reached through an interface qualifier.
    /// A `super`-qualified call before target realization: the checker fixed one supertype
    /// declaration and dispatch is non-virtual, but the physical descriptor and whether the body
    /// lives in a JVM-default holder are target choices. `jvm::module_calls` realizes this into
    /// [`Callee::Special`].
    Super {
        /// Original selected qualifier; representation changes to `owner` do not change it.
        qualifier: TypeName,
        owner: TypeName,
        /// Exact classifier whose instance supplies the nonvirtual dispatch receiver.
        dispatch_owner: TypeName,
        /// The call appears in a different lexical classifier and therefore needs a target-specific
        /// owner bridge; emitting `invokespecial` directly from the inner class is verifier-invalid.
        enclosing_dispatch: bool,
        kind: IrSuperCallKind,
        name: String,
        params: Vec<Ty>,
        ret: Ty,
        interface: bool,
        /// Exact provider realization selected before common lowering. Targets consume this opaque
        /// fact; they do not rediscover a holder/static shape from owner spellings.
        realization: crate::libraries::MemberRealization,
        /// Provider-owned physical descriptor when one exists; source declarations leave it empty
        /// and the target backend derives its ABI from `params`/`ret`.
        descriptor: String,
        /// The function the checker selected: a current-module callable, which also owns any
        /// retained checked default expressions, or a dependency callable. An accessor has no
        /// callable of its own and leaves this unset, since `kind` names its property; so does a
        /// super call a compiler plugin synthesizes. A target realizes a dependency holder's
        /// physical entry from the external case.
        declaration: Option<crate::fir::ResolvedFunctionOverrideTarget>,
        /// Set where `owner`, or a class above it, supplies the selected interface member by
        /// delegation: `name`, `params` and `ret` are then the generated forwarder's own.
        forwarder: Option<Box<IrSuperForwarder>>,
        /// Final semantic parameter ordinals omitted at the checked call site.
        defaults: Vec<u32>,
        source_member: Option<crate::libraries::SourceMember>,
    },
    /// A representation adapter between a value class and its carrier, built by a backend's
    /// value-class lowering at a representation boundary: [`ValueClassAdapter::Box`] takes the
    /// carrier and answers the box (the call has one argument), [`ValueClassAdapter::Unbox`] takes
    /// the box as its dispatch receiver and answers the carrier. It is neither a checked call nor
    /// a declaration of the program, so it carries no declared parameters; the backend that built
    /// it realizes it into its own physical call before emission.
    ValueClassAdapter {
        adapter: ValueClassAdapter,
        owner: TypeName,
    },
    Special {
        owner: TypeName,
        name: String,
        descriptor: String,
        /// `owner` is an INTERFACE (a diamond `super.f()` dispatched to a superinterface's DEFAULT method):
        /// the method reference must be an `InterfaceMethodref` and the call an `invokespecial` on it.
        interface: bool,
        /// Exact source declaration selected for a current-compilation interface body. A JVM backend
        /// may relocate that body according to the requested output mode; dependency realizations
        /// arrive as `Callee::Static` instead and leave this unset.
        source_member: Option<crate::libraries::SourceMember>,
        /// Stable current-module callable when this special call realizes a source declaration.
        /// This remains present in compact-header Pass 2 even when the legacy source-member
        /// coordinate is deliberately absent.
        source: Option<crate::fir::CallableId>,
    },
}

/// The direction of a [`Callee::ValueClassAdapter`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueClassAdapter {
    /// The carrier to the value class's box.
    Box,
    /// The value class's box to its carrier.
    Unbox,
}

/// A compiler-generated entry published by another dependency support unit (a file initializer
/// or a read/write accessor for a dependency top-level property's backing field).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum DependencySupportEntry {
    FileInitializer {
        module: Box<str>,
        file: u32,
    },
    StaticRead {
        module: Box<str>,
        file: u32,
        slot: u32,
    },
    StaticWrite {
        module: Box<str>,
        file: u32,
        slot: u32,
    },
}

/// Source-level member operation selected for a semantic `super` dispatch. This common-IR identity
/// is target-neutral; backends realize the getter/setter spelling and physical invocation shape.
/// An accessor names the property it belongs to, so a backend reaches the property's own
/// realization without deriving it from the accessor's spelling. A dependency's property is named
/// only where a class of this module supplies it by delegation: any other one reached through
/// `super` stays a property operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrSuperCallKind {
    Function,
    PropertyGetter(crate::fir::ResolvedPropertyOverrideTarget),
    PropertySetter(crate::fir::ResolvedPropertyOverrideTarget),
}

/// The Kotlin results an interface-delegation forwarder stands between. A target may carry the
/// forwarder's result the way a member it overrides does, and reads that from the declarations:
/// the types a call carries may already be the target's own representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrForwarderResults {
    /// The result the forwarder declares.
    pub declared: crate::types::Ty,
    /// The results the members it overrides declare, before any substitution.
    pub overridden: Box<[crate::types::Ty]>,
}

/// The interface-delegation forwarder a [`Callee::Super`] enters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrSuperForwarder {
    /// The class whose delegation generates it.
    pub class: TypeName,
    pub member: crate::fir::ResolvedDelegatedMemberId,
    /// The method generated for it, where this file declares the class.
    pub function: Option<FunId>,
    pub results: IrForwarderResults,
}

impl IrSuperForwarder {
    /// A forwarder is a method of its class, whatever a provider realizes the member it answers as.
    pub const REALIZATION: crate::libraries::MemberRealization =
        crate::libraries::MemberRealization::Dispatch;
}

/// The member a [`Callee::Virtual`] dispatches to, as the frontend selected it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IrVirtualTarget {
    /// A checker-selected current-module or dependency function.
    Function(crate::fir::ResolvedFunctionOverrideTarget),
    /// The getter of a checker-selected current-module or dependency property.
    PropertyGetter(crate::fir::ResolvedPropertyOverrideTarget),
    /// The setter of a checker-selected current-module or dependency property.
    PropertySetter(crate::fir::ResolvedPropertyOverrideTarget),
    /// An interface-delegation function forwarder selected directly for a concrete receiver.
    DelegatedFunction {
        member: crate::fir::ResolvedDelegatedMemberId,
        overridden: crate::fir::ResolvedFunctionOverrideTarget,
        results: IrForwarderResults,
        /// Checked type arguments for the forwarder's own declared type parameters.
        type_arguments: Box<[crate::types::Ty]>,
    },
    /// The getter of an interface-delegation property forwarder selected for a concrete receiver.
    DelegatedPropertyGetter {
        member: crate::fir::ResolvedDelegatedMemberId,
        overridden: crate::fir::ResolvedPropertyOverrideTarget,
        results: IrForwarderResults,
        /// Checked type arguments for the forwarder's own declared type parameters.
        type_arguments: Box<[crate::types::Ty]>,
    },
    /// The setter of an interface-delegation property forwarder selected for a concrete receiver.
    DelegatedPropertySetter {
        member: crate::fir::ResolvedDelegatedMemberId,
        overridden: crate::fir::ResolvedPropertyOverrideTarget,
        /// Checked type arguments for the forwarder's own declared type parameters.
        type_arguments: Box<[crate::types::Ty]>,
    },
}

impl Callee {
    /// A non-generic call to `function` defined in this IR file.
    pub fn local(function: FunId) -> Self {
        Self::Local {
            function,
            type_arguments: Box::default(),
        }
    }

    /// A virtual call that a target backend or a compiler plugin builds for its own realization.
    /// It names no frontend selection: the frontend selected no member for it.
    pub fn realized_virtual(
        owner: TypeName,
        name: String,
        descriptor: String,
        params: Option<(Vec<Ty>, Ty)>,
        interface: bool,
    ) -> Self {
        Callee::Virtual {
            owner,
            name,
            descriptor,
            params,
            interface,
            module_target: None,
            target: None,
        }
    }

    /// The function declaration stored in this IR file that owns this call's semantic signature.
    ///
    /// Default-dispatch calls still point at the source function; only their emitted entry point is
    /// synthetic. Keeping that classification here prevents every IR consumer from maintaining its
    /// own list of local/static and ordinary/default variants.
    pub fn source_function(&self) -> Option<FunId> {
        match self {
            Callee::Local { function, .. }
            | Callee::LocalWithDefaults { function, .. }
            | Callee::LocalDefault(function)
            | Callee::ClassStatic { function, .. }
            | Callee::ClassStaticWithDefaults { function, .. }
            | Callee::ClassStaticDefault { function, .. } => Some(*function),
            _ => None,
        }
    }
}

impl super::IrFile {
    /// A virtual call of the checked member property whose source-declared getter is `getter`, the
    /// same selection a source read of that property records. A backend names the call from that
    /// property's realization, never from `name`'s spelling.
    pub(crate) fn declared_getter_call(
        &self,
        owner: TypeName,
        name: String,
        getter: FunId,
    ) -> Callee {
        let (property, ty) = self
            .local_property_layouts
            .iter()
            .find_map(|(&property, layout)| match layout {
                super::IrLocalPropertyLayout::Member {
                    getter: Some(function),
                    ty,
                    ..
                } if *function == getter => Some((property, *ty)),
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!("declared getter {getter} is no checked member property's getter")
            });
        Callee::Virtual {
            owner,
            name,
            descriptor: String::new(),
            params: Some((Vec::new(), ty)),
            interface: false,
            module_target: None,
            target: Some(IrVirtualTarget::PropertyGetter(
                crate::fir::ResolvedPropertyOverrideTarget::Module(property),
            )),
        }
    }
}

impl IrCheckedSubstitution {
    /// The plain (non-reified) type argument `value` a plugin passes for the type parameter at
    /// `ordinal` of the dependency function `callable`.
    pub fn dependency_argument(
        callable: crate::fir::ExternalCallableId,
        ordinal: u32,
        value: Ty,
    ) -> Self {
        Self {
            parameter: crate::fir::FirTypeParameterRef::External { callable, ordinal },
            reified: false,
            value,
            reified_runtime: value,
            additional_bounds: Vec::new(),
        }
    }
}
