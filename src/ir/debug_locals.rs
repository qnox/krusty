//! Backend-neutral identity carried for source and inline debug locals.

use crate::types::TypeName;

use super::{ExprId, FunId, IrFile};

impl IrFile {
    pub fn set_debug_local_provenance(
        &mut self,
        declaration: ExprId,
        provenance: IrDebugLocalProvenance,
    ) {
        self.debug_local_provenance.insert(declaration, provenance);
    }

    pub fn debug_local_provenance(&self, declaration: ExprId) -> Option<IrDebugLocalProvenance> {
        self.debug_local_provenance.get(&declaration).copied()
    }

    /// The anonymous context argument a spliced literal's local binds.
    pub(crate) fn inline_context_parameter(
        &self,
        implementation: FunId,
        parameter: u32,
    ) -> Option<IrDebugLocalProvenance> {
        let identity = self
            .function_parameter_identities(implementation)?
            .get(parameter as usize)?;
        matches!(
            identity.role,
            super::IrParameterRole::AnonymousContextParameter { .. }
        )
        .then_some(IrDebugLocalProvenance::InlineLambdaContextParameter {
            implementation,
            parameter,
            depth: 0,
        })
    }
}

/// Backend-neutral origin of a source or inline debug local.
/// Common lowering retains the source name separately in `IrFile::value_names` and records the
/// semantic role and inline depth here. A target owns separators, escaping, and synthetic spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrDebugLocalProvenance {
    /// A named binding introduced by a lambda's destructured parameter.
    DestructuredParameterComponent { depth: u32 },
    InlineValue {
        role: IrInlineLocalRole,
        depth: u32,
        callee: Option<FunId>,
    },
    /// Receiver parameter of a source lambda whose body was spliced at an inline call site. The
    /// stable function identity leads to [`IrLambdaOrigin`]; no generated method name crosses the
    /// common-IR boundary.
    InlineLambdaReceiver { implementation: FunId },
    /// A value parameter of a source lambda spliced at an inline call site, bound from the call's
    /// operand. kotlinc keeps the parameter's source spelling (`it` stays `it` — the `$iv` suffix
    /// is for the inlined callable's OWN locals); `depth` counts the enclosing expansions the
    /// splice was cloned into, each of which adds one suffix, as a lambda frame marker's does.
    InlineLambdaParameter { depth: u32 },
    /// An unnamed context parameter bound by a spliced lambda's invocation.
    InlineLambdaContextParameter {
        implementation: FunId,
        parameter: u32,
        depth: u32,
    },
    /// A spliced suspend lambda's continuation parameter, bound from the continuation its
    /// invocation passes. It has no source spelling; `depth` counts enclosing expansions as an
    /// [`Self::InlineLambdaParameter`]'s does.
    InlineLambdaContinuation { depth: u32 },
    /// Invocation parameter of a callable reference consumed directly by an inline call. The
    /// ordinal is semantic provenance; each backend owns the physical `pN`-style spelling.
    InlineCallableReferenceParameter { ordinal: u32 },
    /// The inline-depth marker an inline function's expansion opens with, after its operands are
    /// bound. `callee` names the expanded function in common IR when available (`None` for an
    /// external inline expansion with no local declaration). It never grows with nesting: a
    /// debugger reads it as the name of the frame it opens, wherever that frame was cloned to.
    FunctionFrameMarker { callee: Option<FunId> },
    /// The inline-depth marker a property accessor's expansion opens with. It is a
    /// [`Self::FunctionFrameMarker`] whose frame is named by the accessor's own JVM name, which a
    /// written `@JvmName` selects; common lowering records only which accessor was expanded.
    AccessorFrameMarker { accessor: FunId },
    /// A statement with no code that stands where an omitted-default call's `$default` stub
    /// branch for a SUPPLIED parameter was: the branch's code is gone with the supplied value, but
    /// the line it restated after the inline call its default makes stays in the stub's line table.
    DeadDefaultBranch,
    /// A code-free statement standing where the `$default` stub of an inline callee stored a
    /// default lambda that the expansion splices in place: it opens the callee's frame like an
    /// omitted default does, and restates no line.
    DefaultLambdaBranch,
    /// A default lambda's value parameter, stored again inside the frame its splice opens: the
    /// lambda is code of its own class, so its parameter is a local of the frame, declared after
    /// the marker, not an operand bound before it. `depth` counts enclosing expansions as an
    /// [`Self::InlineLambdaParameter`]'s does.
    DefaultLambdaParameter { depth: u32 },
    /// The inline-depth marker a spliced lambda body opens with, after its parameters are bound.
    /// The retained source name is the inline callable the lambda was passed to, and `callee`
    /// identifies its local IR declaration when available; `implementation` leads to the lambda's
    /// [`IrLambdaOrigin`]. `depth` counts the enclosing expansions the splice was cloned into, as
    /// an ordinary inline value's does. `default_entry` records that the call ran the callable's
    /// default entry, which kotlinc names its frames after.
    LambdaFrameMarker {
        callee: Option<FunId>,
        implementation: FunId,
        depth: u32,
        default_entry: bool,
    },
}

impl IrDebugLocalProvenance {
    pub fn inline_value(role: IrInlineLocalRole, depth: u32) -> Self {
        debug_assert!(depth > 0, "an inline expansion depth is one-based");
        Self::InlineValue {
            role,
            depth,
            callee: None,
        }
    }

    pub fn inline_value_for(role: IrInlineLocalRole, depth: u32, callee: FunId) -> Self {
        debug_assert!(depth > 0, "an inline expansion depth is one-based");
        Self::InlineValue {
            role,
            depth,
            callee: Some(callee),
        }
    }

    pub fn nested_inline(self) -> Self {
        match self {
            Self::DestructuredParameterComponent { depth } => {
                Self::DestructuredParameterComponent {
                    depth: depth.saturating_add(1),
                }
            }
            Self::InlineValue {
                role,
                depth,
                callee,
            } => Self::InlineValue {
                role,
                depth: depth.saturating_add(1),
                callee,
            },
            Self::LambdaFrameMarker {
                callee,
                implementation,
                depth,
                default_entry,
            } => Self::LambdaFrameMarker {
                callee,
                implementation,
                depth: depth.saturating_add(1),
                default_entry,
            },
            Self::InlineLambdaParameter { depth } => Self::InlineLambdaParameter {
                depth: depth.saturating_add(1),
            },
            Self::InlineLambdaContextParameter {
                implementation,
                parameter,
                depth,
            } => Self::InlineLambdaContextParameter {
                implementation,
                parameter,
                depth: depth.saturating_add(1),
            },
            Self::DefaultLambdaParameter { depth } => Self::DefaultLambdaParameter {
                depth: depth.saturating_add(1),
            },
            Self::InlineLambdaContinuation { depth } => Self::InlineLambdaContinuation {
                depth: depth.saturating_add(1),
            },
            Self::InlineLambdaReceiver { .. }
            | Self::InlineCallableReferenceParameter { .. }
            | Self::DeadDefaultBranch
            | Self::DefaultLambdaBranch
            | Self::FunctionFrameMarker { .. }
            | Self::AccessorFrameMarker { .. } => self,
        }
    }

    /// Whether this local is an inline-depth marker: a frame boundary for a debugger, never a
    /// value any code reads.
    pub fn is_inline_marker(self) -> bool {
        matches!(
            self,
            Self::FunctionFrameMarker { .. }
                | Self::AccessorFrameMarker { .. }
                | Self::LambdaFrameMarker { .. }
        )
    }
}

/// What a local materialized by an inline expansion IS to the expanded callable. A member inline
/// EXTENSION binds both receivers at once, and Kotlin keeps them distinct — the containing class's
/// `this` and the extension's receiver are different values with different debug identities — so
/// one receiver role cannot stand for the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrInlineLocalRole {
    Value,
    /// A parameter the call omitted, initialized by a copy of its declared default. kotlinc
    /// evaluates it inside the expansion's frame, unlike a supplied operand.
    DefaultedValue,
    /// The containing class's `this`, bound because the inline callable is a member.
    DispatchReceiver,
    /// The receiver the inline callable extends.
    ExtensionReceiver,
    /// The receiver the inline callable extends, when the call omitted an argument and so runs
    /// the callable's default-argument body rather than its own.
    DefaultBodyExtensionReceiver,
    /// The containing class's `this`, when the call omitted an argument and so runs the default-
    /// argument body of a member, which takes it as a value parameter of its own.
    DefaultBodyDispatchReceiver,
    /// The receiver a member inline callable extends, when the call omitted an argument: the
    /// member's default-argument body takes it as a plain value parameter.
    DefaultBodyMemberExtensionReceiver,
}

/// Stable source identity and lexical naming context for one lowered lambda implementation. A
/// source lambda can be lowered more than once (for example into multiple constructors); every such
/// implementation carries the same origin so a backend can realize one closure artifact without
/// recovering identity from generated method names or scanning unrelated expression/value tables.
#[derive(Clone, Debug, PartialEq)]
pub struct IrLambdaOrigin {
    /// File-local semantic identity assigned while a checked source lambda is consumed. It is not
    /// an AST id, text offset, or body locator.
    pub identity: u32,
    /// Semantic classifier whose lexical code container owns the implementation, or `None` for the
    /// package facade. Physical method placement may still be changed by a backend pass.
    pub lexical_owner: Option<TypeName>,
    pub enclosing_name: String,
    pub binding_name: Option<String>,
    /// Source-lambda ordinal for class-mode naming within the rendered lexical context.
    pub ordinal: u32,
    /// Backend-neutral source naming stem of the containing executable declaration. A target owns
    /// the separators and complete physical implementation spelling.
    pub implementation_name: String,
    /// Source-lambda implementation ordinal within the enclosing callable name.
    pub implementation_ordinal: u32,
    /// Parameter position of the source lambda's extension receiver in its common implementation
    /// signature. Captures and context receivers precede it. This semantic coordinate lets inline
    /// expansion preserve the receiver without recognizing the debug placeholder `<this>`.
    pub receiver_parameter: Option<u32>,
    /// Source spelling of a lambda literal's label: its own, else the call it is written in.
    /// `None` for a lambda outside every call, or in a scope that names none (a property
    /// initializer, an assignment, a non-infix operator), and for an anonymous function.
    pub label: Option<String>,
    /// Which source form the implementation was written in.
    pub form: IrLambdaForm,
    /// Whether the source expression carried the `suspend` modifier. This is distinct from the
    /// inferred function type: Kotlin metadata marks an explicit `suspend { ... }` function and
    /// leaves a lambda merely coerced to a suspend function type unmarked.
    pub explicit_suspend: bool,
    /// Whether a suspend lambda's extension receiver directly declares `RestrictsSuspension`.
    pub restricted_receiver: bool,
    /// Whether the body's result is a Java value enhanced to not-null: kotlinc publishes the
    /// lambda's result with `EnhancedNullability` rather than as a platform type.
    pub enhanced_result: bool,
    /// The source attributes (`@ParameterName` of a reflective result) the lambda's checked
    /// function type keeps, for the metadata of the class a suspend lambda compiles to.
    pub result_spelling: crate::spelling::Spelled,
    /// The naming walk's position for the class the lambda would compile to. A lambda spliced into
    /// an inline call writes no class, but a target spells its inline-depth marker from this
    /// provenance. The realized spelling stays in that target's own state.
    pub class_provenance: Option<super::IrLocalClassNameProvenance>,
    /// Set for the copy a deep copy of a declaration body made: it has no checked declaration, so
    /// a class written for it records no function of its own.
    pub deep_copy: bool,
}

impl IrFile {
    /// Whether `function` implements a lambda literal, rather than an anonymous function or a
    /// declaration.
    pub fn is_lambda_literal(&self, function: u32) -> bool {
        self.lambda_origins
            .get(&function)
            .is_some_and(|origin| origin.form == IrLambdaForm::Literal)
    }
}

/// The source form of a lowered function literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrLambdaForm {
    /// A lambda literal (`{ … }`).
    Literal,
    /// An anonymous function expression (`fun(…) { … }`).
    AnonymousFunction,
}

/// How a `catch` parameter was named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrCatchName {
    /// The source spelling, as the declaration wrote it.
    Source(String),
    /// `catch (_: E)`: the parameter declares no name. A target spells this role itself.
    Unused,
}

/// A `catch (e: E)` parameter's debug-local facts.
///
/// A catch binding is DECLARED by its `IrCatch`, not by a `Variable` node, so it has no declaration
/// expression for `IrFile::value_names` and `IrFile::debug_local_provenance` to be keyed by. It
/// carries the same two facts they hold for every other local, in the record that declares it, and
/// a target renders it through the same boundary rather than writing the source spelling out.
#[derive(Clone, Debug)]
pub struct IrCatchBinding {
    /// What the declaration named the parameter.
    pub name: IrCatchName,
    /// Inline provenance. `None` while the binding is still in the body that declared it; an
    /// expansion that clones this catch nests it exactly as it nests an ordinary local's.
    pub provenance: Option<IrDebugLocalProvenance>,
}

impl IrCatchBinding {
    pub(crate) fn source(name: String) -> Self {
        Self {
            name: IrCatchName::Source(name),
            provenance: None,
        }
    }

    /// The binding of `catch (_: E)`, which declares no name.
    pub(crate) fn unused() -> Self {
        Self {
            name: IrCatchName::Unused,
            provenance: None,
        }
    }

    /// The source spelling, absent for an unused parameter.
    pub fn source_name(&self) -> Option<&str> {
        match &self.name {
            IrCatchName::Source(name) => Some(name),
            IrCatchName::Unused => None,
        }
    }

    /// Carry this binding one inline expansion deeper. A binding with no provenance yet is one
    /// this expansion is the first to clone, so it starts at depth one like any copied local.
    pub(crate) fn nest_inline(&mut self) {
        self.provenance = Some(self.provenance.map_or_else(
            || IrDebugLocalProvenance::inline_value(IrInlineLocalRole::Value, 1),
            IrDebugLocalProvenance::nested_inline,
        ));
    }
}
