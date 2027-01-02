//! The constructors a class declares beyond its primary one, and the constructor a delegation
//! reaches.
//!
//! A secondary constructor is neither a function nor a property: it carries its own parameters,
//! defaults, delegation and declaration line, so every phase that needs one of those reads this
//! declaration rather than reconstructing it from the primary or from a body expression.

use super::{
    ClassId, DeclarationAnnotations, ExprId, IrExpr, IrFile, IrGeneratedDeclarationDebug,
    IrParameterCheck, Ty,
};
use crate::types::TypeName;

/// The delegation target of a secondary constructor.
#[derive(Clone, Debug)]
pub enum CtorDelegateTarget {
    /// `this(args)` → `invokespecial` an own `<init>(target_params)` (the primary, or a sibling
    /// secondary). The class init body runs in the reached constructor, not here.
    This {
        target_params: Vec<Ty>,
        target: IrConstructorTarget,
        default_masks: Vec<i32>,
    },
    /// `super(args)` (or implicit) → the exact checker-selected superclass constructor.
    Super {
        owner: TypeName,
        target_params: Vec<Ty>,
        target: IrConstructorTarget,
        default_masks: Vec<i32>,
    },
    /// An enum secondary constructor with no written `this(…)` delegation. Kotlin implicitly
    /// initializes the language enum base with the compiler-supplied entry name and ordinal; a
    /// target backend chooses that base and its physical constructor prefix.
    ImplicitEnumBase,
}

/// The checker-selected constructor a `super(…)`/`this(…)` delegation reaches, as the declaration
/// facts a target's constructor ABI depends on. Lowering records them once from the selection; a
/// backend never recovers them from the target class's IR, which another file may own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrConstructorTarget {
    /// The selected constructor's place in its class: 0 for the primary, `n` for the `n`th
    /// secondary constructor (`secondary_ctors[n - 1]` of a class lowered in this file).
    pub ordinal: u32,
    pub access: IrConstructorAccess,
}

impl IrConstructorTarget {
    /// The primary constructor of an ordinary class, as a compiler-synthesized class reaches its
    /// superclass (`Any`, a lambda or continuation base, an enum base).
    pub const UNRESTRICTED_PRIMARY: Self = Self {
        ordinal: 0,
        access: IrConstructorAccess::Unrestricted,
    };

    /// The selected constructor is its class's primary declaration.
    pub fn primary(self) -> bool {
        self.ordinal == 0
    }
}

/// Who Kotlin lets call a selected constructor, beyond the call already being well-typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrConstructorAccess {
    /// Any caller that selected it: a public, protected or internal constructor of a class that is
    /// not sealed, or a compiler-generated public one.
    Unrestricted,
    /// A `private` constructor of a class that is not sealed: only its own class, and the classes
    /// nested in it.
    Private,
    /// A declared constructor of a `sealed` class, which is always `protected` or `private`: only
    /// the class and its subclasses.
    SealedClass,
}

/// A secondary constructor: `<init>(params)` runs `delegate_prelude`, loads `delegate_args`, calls the
/// delegate target, then runs `body`. `this` is value 0 and parameters are values `1..=params.len()`.
#[derive(Clone, Debug)]
pub struct IrSecondaryCtor {
    /// User annotations declared on this constructor, split by JVM retention — the constructor
    /// analogue of [`IrFile::function_annotations`] (a secondary constructor is not an
    /// [`IrFunction`], so it carries them directly).
    pub annotations: DeclarationAnnotations,
    /// Checked annotations in source parameter order, excluding synthetic prefixes.
    pub parameter_annotations: Vec<DeclarationAnnotations>,
    /// Stable source byte offset of a declared constructor. Generated constructors use
    /// `u32::MAX`; their producer records any later placement rule by exact identity.
    pub source_order: u32,
    /// The source lines this constructor's declaration owns. A backend must never recover one of
    /// them from whichever descendant expression happens to carry provenance: a default
    /// initializer, a delegation and the declaration itself are different source facts on
    /// different lines.
    pub lines: IrSecondaryCtorLines,
    /// Compiler-supplied leading parameters shared by every constructor of the class. These occupy
    /// body value slots before `params`, but are absent from Kotlin source metadata and default masks.
    pub prefix_params: Vec<Ty>,
    pub params: Vec<Ty>,
    /// Source type spellings for this exact constructor declaration, recorded before syntax is
    /// discarded so metadata emission never has to recover aliases from an owner or parameter
    /// type.
    pub declared_spellings: crate::spelling::DeclaredSpellings,
    /// SOURCE parameter names paired with SEMANTIC (checker-resolved) types — what the class
    /// `@Metadata` `Constructor` record describes (`params` above are the erased IR realization,
    /// which loses fun-type shapes and generic arguments). This is metadata payload, not a
    /// publication sentinel: [`Self::metadata_visibility`] alone decides whether a record exists.
    pub named_params: Vec<(String, Ty)>,
    /// Publish this constructor in Kotlin metadata with the recorded semantic visibility. `None`
    /// means the constructor is a target/compiler realization with no Kotlin declaration record,
    /// independently of its parameter names, arity, descriptor, or [`Self::synthetic`] flag.
    pub metadata_visibility: Option<crate::types::Visibility>,
    /// Whether a caller must use the constructed value, as the checker resolved it; written to the
    /// `Constructor` metadata record.
    pub return_value_status: crate::types::ReturnValueStatus,
    /// Debug representation for a compiler-generated constructor. Source constructors derive their
    /// own tables from source declarations and leave this as `None`.
    pub generated_debug: IrGeneratedDeclarationDebug,
    /// Index into `named_params` of a `vararg` parameter, for the `Constructor` metadata record.
    pub vararg_index: Option<usize>,
    pub defaults: Vec<Option<ExprId>>,
    /// Source-ordered temp declarations for delegation arguments.
    pub delegate_prelude: Vec<ExprId>,
    pub delegate_args: Vec<ExprId>,
    /// Semantic target-parameter ordinals omitted at this delegation site. A backend derives its
    /// own default-constructor ABI (for example JVM masks and marker) from these checked ordinals.
    pub default_parameters: Vec<u32>,
    pub body: Option<ExprId>,
    /// Which `<init>` this constructor delegates to, and whether it runs the class init body.
    pub delegate: CtorDelegateTarget,
    /// kotlinc marks this ctor `ACC_SYNTHETIC` (0x1000) — e.g. a `@Serializable` deserialization ctor.
    pub synthetic: bool,
    /// A HIDDEN-deprecated generated constructor that the platform's own language may still call:
    /// kotlinc's no-arg plugin constructor, hidden from Kotlin callers but reachable by
    /// reflection-driven platform frameworks (KT-80649). A backend states that visibility in its
    /// own terms.
    pub platform_visible: bool,
    /// A DECLARED parameter was value-class-typed (recorded by the value-class pass before erasure):
    /// the ctor gets kotlinc's PRIVATE + public synthetic `(…, DefaultConstructorMarker)` ABI, and
    /// its metadata record names the marker form.
    pub vc_params: bool,
    /// Per DECLARED parameter, the entry check a JVM backend realized for it (see
    /// `crate::jvm::parameter_assertions`); the backend quotes the parameter's name when emitting it.
    pub param_checks: Vec<Option<IrParameterCheck>>,
}

/// The source lines a secondary constructor's DECLARATION owns, each recorded where the syntax was
/// live. All are 1-based; 0 means unknown, which is every generated constructor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IrSecondaryCtorLines {
    /// The `constructor` keyword — where the synthetic default overload enters.
    pub decl_line: u32,
    /// The written delegation keyword or the signature's closing parenthesis for an implicit call.
    pub delegation_line: u32,
    /// The declaration's last line — its delegation's closing `)` or its block's `}`.
    pub decl_end_line: u32,
    /// The written signature from the constructor keyword through its parameter list.
    pub signature_span: Option<crate::diag::Span>,
}

impl IrSecondaryCtorLines {
    /// The delegation's recorded line, falling back to the declaration for generated code.
    pub fn delegation_call_line(&self) -> Option<u32> {
        [self.delegation_line, self.decl_line]
            .into_iter()
            .find(|&line| line != 0)
    }
}

/// The source lines a class's primary constructor owns. All are 1-based; 0 means not recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrPrimaryCtorLines {
    /// The constructor declaration's own start — its `constructor` keyword, or its parameter list's
    /// `(` — where its trailing `return` maps, and where a JVM value class's rebuilt private
    /// `<init>` maps. 0 for a constructor the header did not write.
    pub decl_line: u32,
    /// Where a target lowering rebuilt the whole constructor body. Its delegation and trailing
    /// return both use this line; 0 keeps the checked body's distinct source positions.
    pub rebuilt_body_line: u32,
    /// The primary supertype delegation's own line (`base_class_span`), where kotlinc maps an
    /// inner class's implicit outer receiver passed to an inner superclass constructor.
    pub super_call_line: u32,
}

impl super::IrClass {
    /// The line a primary constructor's delegating call is at: where a lowering re-anchored it, or
    /// otherwise where kotlinc builds it — the declaration's start, annotations included.
    pub fn primary_delegation_line(&self) -> Option<u32> {
        // A script's constructor is its statements; the delegation has no source line of its own.
        if self.is_script {
            return None;
        }
        [
            self.primary_ctor_lines.rebuilt_body_line,
            self.decl_start_line,
            self.decl_line,
        ]
        .into_iter()
        .find(|&line| line != 0)
    }
}

/// A compiler-generated secondary constructor's semantic role. Producers record this exact class
/// and ordinal edge once; later plugin/backend phases must not recover the constructor from
/// `synthetic`, its parameter arity, descriptor, or generated spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrSecondaryConstructorRole {
    SerializationDeserialization,
    /// kotlinc's no-arg plugin's zero-argument constructor.
    NoArg,
}

/// The static `constructor-impl` the JVM value-class pass realizes a published secondary
/// constructor as. The class's declaration record describes the source constructor; this links it,
/// by its ordinal among the class's secondary constructors, to that exact physical handle for
/// downstream frontend resolution.
#[derive(Clone, Debug)]
pub struct IrJvmValueClassSecondaryCtor {
    pub ordinal: usize,
    pub descriptor: String,
}

/// Why one primary-constructor parameter exists.
///
/// Common lowering selects a synthetic parameter by this role. The absence of a source name, or of
/// a capture record, is not a role: an enclosing instance and a capture are both unnamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrCtorParameterProvenance {
    /// A parameter a source declaration or another compiler-generated declaration wrote.
    Value,
    /// A closure value carried ahead of the parameters the source wrote.
    Capture,
    /// The enclosing instance of an inner class. A backend may format this as `this$0`.
    EnclosingInstance,
    /// The completion parameter of a generated continuation constructor.
    Continuation,
    /// The dispatch receiver a generated continuation constructor stores.
    ContinuationDispatchReceiver,
    /// A script's implicit receiver, numbered in its definition's order, which a script takes
    /// after its template's parameters.
    ScriptReceiver { ordinal: u32 },
}

/// A constructor parameter that carries a value a local or anonymous class captures from its
/// enclosing scope. kotlinc's LocalDeclarationsLowering adds it ahead of the declared parameters,
/// stores it before the super call, and leaves it out of the class's metadata: it has no source
/// value parameter, so [`IrCtorArg::name`](super::IrCtorArg::name) stays `None`. The captured
/// declaration's source identity is kept here, and a backend formats it for its own ABI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrConstructorCapture {
    /// The captured declaration's source name (`a` for a captured `val a`).
    pub source_name: Box<str>,
    /// What the capture is when it holds a receiver rather than a value.
    pub receiver: Option<IrCapturedReceiver>,
    /// When the captured declaration is a `crossinline` parameter, captured here directly or
    /// through any chain of enclosing callables and classes: that parameter's value slot in the
    /// inline function that declares it, the operand an expansion of that function binds. Lowering
    /// records it where the capture is produced, and a call-site copy remaps it through the
    /// expansion's bindings; a target reads it instead of tracing the constructor operand back.
    pub crossinline_parameter: Option<u32>,
    /// The parameter was added when an inline lambda's capture was lifted onto this class. kotlinc
    /// stores it and names the field, and leaves it out of the constructor's local-variable table.
    pub inlined: bool,
    /// Whether this captured variable is held in a mutable shared cell (`Ref$*Ref` on the JVM)
    /// rather than passed by value, including when the cell stays fieldless in constructor code.
    pub shared_cell: bool,
}

impl IrFile {
    /// The element type of the shared mutable-local cell that parameter `parameter` of `class`'s
    /// constructor receives, or `None` when it receives a plain value. A cell either fills a
    /// capture field (recorded in `shared_class_capture_fields`) or is a compiler-supplied prefix
    /// parameter the constructor only forwards, which its [`IrConstructorCapture`] marks
    /// `shared_cell`. Every target and lowering reads this one rule; none re-derives it.
    pub fn constructor_shared_cell_element(&self, class: ClassId, parameter: usize) -> Option<Ty> {
        let declaration = &self.classes[class as usize];
        let argument = declaration.ctor_args.get(parameter)?;
        argument
            .field_index
            .and_then(|field| {
                self.shared_class_capture_fields
                    .get(&(class, field))
                    .copied()
            })
            .or_else(|| {
                (parameter < declaration.constructor_prefix_count as usize
                    && argument.provenance == super::IrCtorParameterProvenance::Capture
                    && argument
                        .capture
                        .as_ref()
                        .is_some_and(|capture| capture.shared_cell))
                .then_some(argument.ty)
            })
    }
}

/// What a captured receiver was in source. kotlinc's LocalDeclarationsLowering names each kind's
/// field and constructor parameter differently, so a target formats its names from this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrCapturedReceiver {
    /// The instance of the enclosing class `classifier`: the class whose member the capture is
    /// written in, or one further out when the capture is in a local class's member.
    Enclosing {
        classifier: TypeName,
        owner: Option<crate::fir::DeclarationId>,
    },
    /// The extension receiver of the named callable with this source name, and whether that
    /// callable is a local function or the declaration the capture is written in.
    Callable {
        label: Box<str>,
        owner: crate::fir::CapturedCallableOwner,
    },
    /// A lambda's or anonymous function's receiver, with the lambda's label when it has one.
    Lambda(Option<Box<str>>),
    /// A suspend lambda's receiver, with the lambda's label when it has one: an ordinary value
    /// parameter of the class kotlinc makes of the lambda.
    SuspendLambda(Option<Box<str>>),
    /// A context parameter that is an implicit receiver: its kind, the declared types of its
    /// rung's context parameters of that kind, in order, and its own position among them.
    Context {
        kind: crate::types::CapturedContextKind,
        types: Box<[Ty]>,
        index: u32,
    },
}

/// The constructors the compiler generates for a class, by role, and the calls that select one.
impl IrFile {
    pub(crate) fn record_generated_secondary_constructor(
        &mut self,
        class: ClassId,
        role: IrSecondaryConstructorRole,
        ordinal: u32,
    ) {
        let owner = self.classes[class as usize].fq_name_id();
        assert!(
            self.generated_secondary_constructors
                .insert((owner, role), ordinal)
                .is_none(),
            "a generated secondary-constructor role has one exact declaration"
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_generated_secondary_constructor_for_test(
        &mut self,
        class: ClassId,
        role: IrSecondaryConstructorRole,
        ordinal: u32,
    ) {
        self.record_generated_secondary_constructor(class, role, ordinal);
    }

    pub(crate) fn generated_secondary_constructor(
        &self,
        class: ClassId,
        role: IrSecondaryConstructorRole,
    ) -> Option<u32> {
        self.generated_secondary_constructor_by_owner(
            self.classes[class as usize].fq_name_id(),
            role,
        )
    }

    /// Whether this ordinal is a constructor the compiler GENERATED for `owner`.
    ///
    /// Such a constructor records no generic `Signature`: the attribute exists for a source or Java
    /// caller, and nothing in source can name it.
    pub fn is_generated_secondary_constructor(&self, owner: TypeName, ordinal: u32) -> bool {
        self.generated_secondary_constructors
            .iter()
            .any(|((registered_owner, _), registered)| {
                *registered_owner == owner && *registered == ordinal
            })
    }

    pub fn generated_secondary_constructor_by_owner(
        &self,
        owner: TypeName,
        role: IrSecondaryConstructorRole,
    ) -> Option<u32> {
        self.generated_secondary_constructors
            .get(&(owner, role))
            .copied()
    }

    pub(crate) fn record_generated_secondary_constructor_call(
        &mut self,
        expression: ExprId,
        class: ClassId,
        role: IrSecondaryConstructorRole,
        ordinal: u32,
    ) {
        assert!(
            self.generated_secondary_constructor_calls
                .insert(expression, (class, role, ordinal))
                .is_none(),
            "a constructor expression has one selected generated declaration"
        );
    }

    pub fn generated_secondary_constructor_call(
        &self,
        expression: ExprId,
    ) -> Option<(ClassId, IrSecondaryConstructorRole, u32)> {
        self.generated_secondary_constructor_calls
            .get(&expression)
            .copied()
    }
}

/// The custom serializer CLASS a source classifier's `@Serializable(with = …)` names, constructed
/// by the classifier's generated `serializer(…)` accessor through the primary constructor the
/// serialization frontend selected and validated. A backend plugin realizes exactly this choice;
/// it never inspects the serializer's constructors itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrCustomSerializerConstruction {
    pub serializer: TypeName,
    /// The selected constructor's declared parameter types.
    pub parameters: Box<[Ty]>,
    /// The accessor's operand ordinal passed to each constructor parameter, in parameter order.
    pub operands: Box<[u32]>,
    pub target: IrCustomSerializerConstructorTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrCustomSerializerConstructorTarget {
    /// A constructor of this module, with the declaration the checker selected: a construction in
    /// another file than the class's is linked to its constructor entry by that declaration.
    Module(IrConstructorTarget, crate::fir::DeclarationId),
    External(super::IrExternalConstructorTarget),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IrCheckedConstructorTarget {
    Module(crate::fir::CallableId),
    External {
        declaration: crate::fir::ExternalCallableId,
        classifier: TypeName,
        /// The selected parameters specialized at this delegation; argument mapping reads these.
        parameters: Vec<Ty>,
        /// The same parameters before classifier type-argument substitution (`Base<T>(T)` keeps
        /// `T` when delegated to as `Base<Money>(value)`). They are the super-constructor operand
        /// destinations a target represents values against.
        declared_parameters: Vec<Ty>,
    },
}

/// Exact dependency constructor selected by checked FIR, with an optional backend realization.
///
/// `declaration` is provider-neutral and survives common lowering. A target backend fills
/// `descriptor` from that identity before emission; common lowering never derives a physical ABI
/// from the call site's specialized semantic parameter types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrExternalConstructorTarget {
    pub declaration: crate::fir::ExternalCallableId,
    pub descriptor: Option<String>,
    /// The delegation leaves arguments out, so it reaches the dependency's default-argument entry
    /// of this constructor: the constructor's whole frame, with a placeholder in each omitted
    /// parameter, then the omission masks.
    pub default_entry: bool,
    /// The operands ahead of the declared parameters in the delegation: the enclosing instance of
    /// an inner dependency superclass. The default entry's omission masks count only the
    /// declared parameters after them.
    pub prefix: u32,
}

impl IrExternalConstructorTarget {
    pub fn unresolved(declaration: crate::fir::ExternalCallableId) -> Self {
        Self {
            declaration,
            descriptor: None,
            default_entry: false,
            prefix: 0,
        }
    }
}

impl IrFile {
    pub fn new_external(
        &mut self,
        internal: &str,
        ctor_desc: impl Into<String>,
        args: Vec<ExprId>,
    ) -> ExprId {
        self.new_external_name(crate::types::type_name(internal), ctor_desc, args)
    }

    /// An external construction whose classifier is already resolved.
    pub fn new_external_name(
        &mut self,
        internal: TypeName,
        ctor_desc: impl Into<String>,
        args: Vec<ExprId>,
    ) -> ExprId {
        self.add_expr(IrExpr::New {
            internal,
            args,
            ctor_params: None,
            declared_params: None,
            ctor_desc: Some(ctor_desc.into().into_boxed_str()),
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    pub fn new_cross_file(&mut self, internal: &str, params: Vec<Ty>, args: Vec<ExprId>) -> ExprId {
        let internal = crate::types::type_name(internal);
        self.add_expr(IrExpr::New {
            internal,
            args,
            ctor_params: Some(params),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    /// The selected constructor declaration's own parameter types a construction carries; `None`
    /// for a construction synthesized without a checked declaration, or for another node.
    pub fn construction_declared_params(&self, construction: ExprId) -> Option<&[Ty]> {
        match self.expr(construction) {
            IrExpr::New {
                declared_params, ..
            } => declared_params.as_deref(),
            _ => None,
        }
    }

    /// The checker-selected constructor a source construction reaches; `None` for a construction
    /// synthesized without a checked selection.
    pub fn construction_target(&self, construction: ExprId) -> Option<IrConstructorTarget> {
        self.construction_targets.get(&construction).copied()
    }
}
