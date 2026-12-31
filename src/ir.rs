//! `krusty-ir` — the backend-agnostic, typed common IR.
//!
//! This is the shared layer between the front end (lex/parse/resolve) and the platform backends
//! (JVM today; WASM/JS future — see `docs/ARCHITECTURE.md`). It deliberately mirrors the **Kotlin
//! IR** node taxonomy (`IrClass`/`IrFunction`/`IrCall`/`IrWhen`/…) rather than inventing a novel
//! design, and it is **not** a low-level IR like LLVM — the JVM/JS/WASM targets are managed VMs that
//! need Kotlin's types, nullability, and object model preserved (which LLVM/MLIR discard too early).
//!
//! Representation choices (primitive vs boxed, erasure, calling conventions) are **not** encoded
//! here — they are decided by each backend's lowering of these nodes. Types are expressed in Kotlin
//! terms (`Ty`), never JVM descriptors.
//!
//! Storage follows krusty's index-based invariant: nodes live in parallel `Vec` arenas keyed by
//! `u32` ids (no `Box`/`Rc` graphs; bulk-freeable). Lowering (`ast → ir`) and the JVM backend
//! consuming IR are the next phases; today this module defines the node set + a builder + a printer.

use crate::kt_string::KtString;
use crate::types::{Ty, TypeName, TypeNameList};

mod checked_klib_facts;
mod function_facts;
pub use function_facts::{
    FunctionFactColumn, FunctionFacts, IrVersionWrapper, ReifiedMarkerFunction,
};
mod checked_klib_sam;
pub(crate) use checked_klib_facts::{CheckedKlibDependencyFacts, CheckedKlibTypeFacts};
pub(crate) use checked_klib_sam::{CheckedKlibSamDeclaration, KlibSamKey};
mod checked_member_call_edge;
pub(crate) use checked_member_call_edge::CheckedMemberCallEdge;

pub type ExprId = u32;
pub type FunId = u32;
pub type ClassId = u32;

mod origin;
mod primitive_comparison;
pub use origin::IrNodeOrigin;
pub use primitive_comparison::{direct_primitive_compare, DirectPrimitiveCompare};

mod annotations;
mod bindings;
mod bottom_values;
mod bridges;
mod callee;
mod cast_targets;
mod catches;
mod checked_types;
mod class_activation;
mod companion_blocks;
mod compiled_inline_calls;
mod unit_only_scaffolding;
pub use compiled_inline_calls::{CompiledInlineOperands, SameModuleInlining};
mod constants;
mod constructors;
mod default_arguments;
mod endless_loops;
mod enum_switch_whens;
mod shared_cell_aliases;
pub mod version_overloads;
pub use enum_switch_whens::EnumSwitchWhen;
mod declared_hierarchy;
mod emitted_body_roots;
mod plugin_file_facts;
pub use plugin_file_facts::PluginFileFacts;
mod enums;
mod fresh_values;
mod host_imports;
pub use host_imports::IrHostImport;
mod js_externals;
pub use js_externals::{
    IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType,
};
mod expect_actualization;
pub(crate) use expect_actualization::actualized_classifier_identities;
mod expression_copy;
pub(crate) use expression_copy::{
    rebind_declaration_argument_boundaries, truncate_expression_facts,
};
mod expression_provenance;
pub use emitted_body_roots::{emitted_body_roots, emitted_declaration_roots, EmittedDeclaration};
mod cast_erasure;
pub mod field_flags;
pub mod fields;
mod function_scope;
pub use cast_erasure::cast_erasure;
pub use cast_targets::{CastParameterNames, SelectedAliasShape, WrittenNameSource};
mod generic_signature;
pub use generic_signature::{
    erased_occurrence, erased_upper_bound, primary_bound, IrGenericSig, IrTypeParameter,
};
mod coroutine_runtime;
mod inline_copies;
pub mod number_runtime;
mod range_runtime;
pub use coroutine_runtime::{IrCoroutineBase, IrCoroutineInbox, IrCoroutineRuntime};
mod inline_return_frame_bodies;
mod specialized_copies;
pub use range_runtime::{IrRangeBounds, IrRangeRuntime, IrRuntimeProperty, UnsignedWidening};
pub use specialized_copies::{IrInlineCallee, IrSpecializedAnonymousClass, IrSpecializedFunction};
mod suspension_points;
pub use suspension_points::*;
mod body_constant_folding;
mod intrinsic;
mod klib_checks;
mod read_operands;
pub use klib_checks::{IrKlibChecks, IrTypeCheck, NullablePrimitiveUnbox};
mod interface_delegation;
pub use interface_delegation::IrInterfaceDelegationOrigin;
mod jvm_accessor_names;
pub use jvm_accessor_names::{JvmAccessorNames, JvmAccessorSide};
mod jvm_delegate_realization;
mod jvm_static_realization;
pub mod lambda_classes;
pub(crate) mod lambda_exits;
mod lifting_sequences;
pub mod local_class_names;
pub(crate) use local_class_names::{ty as remap_type, IdentityRemap};
mod local_delegates;
mod loop_exits;
mod site_class_names;
pub use local_delegates::IrLocalDelegateAccess;
pub use local_delegates::{IrInlineDeclaration, IrLocalDelegateAccessorPlan, IrLocalDelegatePlan};
mod declared_parameters;
pub use declared_parameters::IrDeclaredParameters;
pub mod function_bridge_parameters;
mod function_positions;
pub use function_positions::IrFunctionPosition;
pub mod local_property_references;
pub mod module_records;
mod negations;
mod node_positions;
mod node_types;
pub mod reflected_type_parameters;
pub use node_positions::IrNodePosition;
pub use node_types::{IrNodeTypeColumn, IrNodeTypes};
mod ktype_construction;
mod null_checks;
mod operators;
mod overrides;
mod package_declarations;
mod progression;
mod properties;
mod property_layouts;
pub mod referenced_classifiers;
mod references;
mod reified_markers;
mod reified_templates;
mod reproduced_plugin_defects;
mod sam_function_value_adapter;
mod sam_target;
mod type_tests;
#[cfg(test)]
pub(crate) use type_tests::settled_instance_answer;
pub(crate) use type_tests::{admits_null_at_runtime, SafeCastShape};
mod source_debug;
pub(crate) use source_debug::SourceDebug;
mod static_properties;
mod type_check_role;
mod type_parameter_declarations;
pub use type_parameter_declarations::TypeParameterDeclaration;
pub mod type_reflection;
mod value_class_constructors;
mod value_class_facts;
mod when_facts;

pub use crate::enclosing_declarations::EnclosingDeclaration;
/// A declared type's checked source spelling, which the IR carries per declaration
/// ([`IrFile::prop_declared_spellings`]) as part of its contract with backends and plugins.
pub use crate::fir::{
    CallableId, ExternalCallableId, ExternalPropertyId, PropertyId, ResolvedFunctionOverrideTarget,
    ResolvedParameterIdentity, ResolvedPropertyOverrideTarget, SourceFileId,
};
pub use crate::libraries::ZeroDivisorCheck;
pub use crate::spelling::{Spelled, TypeUseAnnotation};
pub use crate::types::EqualityMode;
pub(crate) use annotations::PackagePropertyAnnotations;
pub use annotations::{
    AccessorAnnotations, AnnoRetention, AnnoValue, AppliedAnnotation, DeclarationAnnotations,
    FieldAnnotations, PropertyAnnotations, RetainedAnnotation,
};
pub use bindings::IrBindingStability;
pub(crate) use bottom_values::complete_bottom_value;
pub use bottom_values::IrBottomValueCompletion;
pub use bridges::{
    Bridge, BridgeAccessorRole, BridgeKind, BridgeParameter, BridgePropertyImplementation,
    CollectionBarrierCheck, CollectionBarrierParameter, CollectionBarrierPlan,
};
pub use callee::{
    Callee, DependencySupportEntry, IrCallOperator, IrDelegatedForwarder, IrSuperCallKind,
    IrVirtualTarget, ValueClassAdapter,
};
pub use catches::IrCatch;
pub use class_activation::{IrActivationTriggers, IrClassActivation, IrClassActivationStep};
pub use companion_blocks::{IrCompanionBlockProperty, IrCompanionBlocks, IrStaticPlacement};
pub use constants::IrConst;
pub use constructors::{CtorDelegateTarget, IrSecondaryConstructorRole};
pub use constructors::{
    IrCapturedReceiver, IrConstructorCapture, IrCtorParameterProvenance,
    IrJvmValueClassSecondaryCtor,
};
pub use constructors::{
    IrCheckedConstructorTarget, IrExternalConstructorTarget, IrPrimaryCtorLines, IrSecondaryCtor,
    IrSecondaryCtorLines,
};
pub use constructors::{
    IrConstructorAccess, IrConstructorTarget, IrCustomSerializerConstruction,
    IrCustomSerializerConstructorTarget,
};
pub use enums::{EnumSwitchRegistration, IrCheckedEnumEntryBody, IrEnumEntry};
pub use expression_provenance::{
    EnumValueOfDeclaration, IrBuiltinCall, IrBuiltinCallKind, IrConcatForm, IrConcatStep,
    IrShortCircuitKind, IrWhenOrigin,
};
pub use field_flags::IrfFlags;
pub use fields::IrField;
pub use function_scope::IrFunctionScope;
pub use intrinsic::IrIntrinsic;
pub use ktype_construction::{KTypeConstruction, ListFunction};
pub use lambda_classes::{IrInvokeBridge, IrLambdaCapture, IrLambdaClass, IrSamWrapperClass};
pub(crate) use lifting_sequences::IrLiftingEntry;
pub use lifting_sequences::{AddedMember, IrLiftingRoot, IrLiftingSequence};
pub use local_class_names::{
    IrClassDeclarationContext, IrLocalClassNameProvenance, IrLocalClassNameRoot, IrLocalClassOwner,
};
pub use local_property_references::IrLocalPropertyReference;
pub use module_records::{
    IrCallableTypeParameter, IrClassifierKind, IrHeaderAnnotation, IrModuleCallable,
    IrModuleClassifier, IrModuleConstructions, IrModuleConstructor, IrModuleMemberAccess,
    IrModuleSource, IrOverriddenFunction,
};
pub use null_checks::{NullCheck, NullCheckSite};
pub use operators::{IrBinOp, IrTypeOp};
pub use overrides::{IrFunctionOverride, IrPropertyImplementation, IrPropertyOverride};
pub use package_declarations::{
    IrEntryPoint, IrExternalDeclaration, IrPackageFunction, IrPackageProperty,
    IrPackageTypeParameter, MainEntryParameters,
};
pub use progression::{IrProgressionSource, IrRuntimeConstruction, IrRuntimeFunction};
pub use properties::{
    IrAccessorLines, IrCheckedProperty, IrInlinePropertySplice, IrInlineTypeSubstitution,
    IrMemberKind, IrModuleProperty, IrProperty, IrPropertyDeclarationSource, IrPropertyModality,
    IrPropertyModifiers, IrPropertyOrigin, MemberExtProp, PrivatePropertyAccessorCall,
};
pub use property_layouts::IrLocalPropertyLayout;
pub use references::{
    record_reflective_classifiers, BoundContextUnbox, FuncRef, IrCallableReference,
    IrCallableReferenceTarget, IrClassifierCallable, IrConstructorReferenceDeclaration,
    IrPropertyFunctionReference, IrReferencedProperty, PropRef, ReflectedCallable,
};
pub use sam_target::{
    IrSamMethod, IrSamMethodFrame, IrSamPlacement, IrSamTarget, IrSamTypeParameter,
};
pub use site_class_names::{IrSiteClassContainer, IrSiteClassName};
pub use static_properties::{
    IrStatic, IrStaticAccessor, IrStaticAccessors, IrStaticPhase, IrStaticPhases,
};
pub use type_check_role::TypeCheckRole;
pub use type_reflection::IrGenericTopLevelProperty;
use type_reflection::TypeReflectionFacts;

/// What checking decided about a context argument's evaluation, recorded with the argument so a copy
/// of the call keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IrContextArgumentRole {
    /// A value argument, or a context argument written as an ordinary source argument.
    #[default]
    Ordinary,
    /// A context parameter or implicit receiver the scope supplied. It is no source argument, so it
    /// never reorders a call's written operands.
    Implicit,
    /// An explicit context argument evaluated after the extension receiver, as it is written,
    /// although it is passed before it.
    AfterReceiver,
}

/// One checker-selected argument after source-order evaluation has been preserved. Parameter
/// ordinals and omitted/default/vararg decisions are semantic facts; no later phase remaps them.
#[derive(Clone, Debug, PartialEq)]
pub enum IrCheckedArgument {
    Expression {
        parameter: u32,
        value: ExprId,
        /// Whether checking selected this argument from the scope or ordered it after the receiver.
        context: IrContextArgumentRole,
    },
    Default {
        parameter: u32,
    },
    Vararg {
        parameter: u32,
        array_type: Ty,
        elements: Vec<(ExprId, bool)>,
        /// The source line the argument begins on: its first element's (kotlinc's `IrVararg`
        /// offsets). `0` for an argument the compiler generated, which has no position.
        source_line: u32,
    },
}

/// One supplied argument edge whose declaration parameter mentions a type parameter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrDeclarationArgumentBoundary {
    pub argument: ExprId,
    pub parameter: u32,
    pub declaration: crate::types::Ty,
    pub retarget_coercion: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrCheckedSubstitution {
    pub parameter: crate::fir::FirTypeParameterRef,
    /// Exact declaration capability published by checked FIR; ordinary generic substitutions are
    /// not runtime reification operations.
    pub reified: bool,
    pub value: Ty,
    /// Runtime classifier selected for a reified operation. See
    /// [`crate::fir::FirTypeSubstitution::reified_runtime`].
    pub reified_runtime: Ty,
    pub additional_bounds: Vec<Ty>,
}

impl IrCheckedSubstitution {
    /// The common-IR form of checked FIR type arguments.
    pub fn lower(values: &[crate::fir::FirTypeSubstitution]) -> Vec<Self> {
        values
            .iter()
            .map(|substitution| Self {
                parameter: substitution.parameter,
                reified: substitution.reified,
                value: substitution.value.get(),
                reified_runtime: substitution.reified_runtime.get(),
                additional_bounds: substitution
                    .additional_bounds
                    .iter()
                    .map(|bound| bound.get())
                    .collect(),
            })
            .collect()
    }

    /// This substitution for the same-ordinal type parameter of `callable`, when it binds a type
    /// parameter of a dependency function: a call rewritten to another generic dependency function
    /// that declares its parameters in the same order.
    pub fn rebound_to(mut self, callable: ExternalCallableId) -> Self {
        if let crate::fir::FirTypeParameterRef::External { ordinal, .. } = self.parameter {
            self.parameter = crate::fir::FirTypeParameterRef::External { callable, ordinal };
        }
        self
    }
}

/// How a call passes the omission mask of an inline declaration that fills its own defaults: the
/// mask is the call operand at `mask`, an integer constant whose set bits name the omitted
/// parameters, and the declaration's body tests it. `parameters` gives the operand each source
/// parameter's ordinal names, so a target that inlines the body resolves the tests with the call's
/// own mask and enters each omitted parameter without a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrInlineDefaultMask {
    pub mask: u32,
    pub parameters: Vec<u32>,
    /// The value-parameter ordinals that declare a default and receive an argument: the body
    /// stores the default into them, so a lambda passed for one is a function value, not inlined.
    pub value_parameters: Vec<u32>,
}

/// One source constructor after checked FIR has been consumed. The stable declaration ordinal
/// distinguishes the primary constructor (`0`) from secondary constructors (`1..`). Delegation is
/// retained as an already-selected checked operation; no later phase may repeat constructor lookup
/// or argument mapping.
#[derive(Clone, Debug)]
pub struct IrCheckedConstructorBody {
    pub class: ClassId,
    pub ordinal: u32,
    /// Fully checked annotations on this source constructor. The transient Pass-2 declaration
    /// metadata handoff attaches them by stable declaration identity before finalization turns a
    /// secondary constructor into its durable common-IR form.
    pub annotations: DeclarationAnnotations,
    /// Checked annotations in written value parameter order.
    pub parameter_annotations: Vec<DeclarationAnnotations>,
    pub parameters: Vec<(String, Ty)>,
    pub defaults: Vec<Option<ExprId>>,
    pub delegation: Option<ExprId>,
    pub body: Option<ExprId>,
    /// The ordinary constructor FIR has been consumed. Signature defaults may be attached to the
    /// predeclared constructor before this becomes true.
    pub body_attached: bool,
}

#[derive(Clone, Debug)]
pub struct IrCheckedClassInitializer {
    pub declaration: crate::fir::DeclarationId,
    pub initialization_order: u32,
    /// The declaration's source position, the key properties (`IrStatic::source_order`,
    /// `IrCheckedProperty::source_order`) and functions (`FunctionFacts::source_order`) order by.
    pub source_order: u32,
    pub class: ClassId,
    pub body: ExprId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrPropertyDispatch {
    Ordinary,
    Super { owner: TypeName, interface: bool },
}

/// Checked semantic shape of an annotation constructor call. The common IR retains the annotation
/// interface and lexical scope; a backend chooses the concrete runtime implementation and name.
#[derive(Clone, Debug)]
pub struct IrAnnotationConstruction {
    pub interface: TypeName,
    pub members: Vec<(String, Ty)>,
    pub arguments: crate::libraries::AnnotationArgumentProvenance,
    /// Constructor defaults as lowered declarations, not evaluated call operands.
    pub defaults: Vec<Option<ExprId>>,
    /// The lexical scopes this construction is evaluated in; `None` is the file facade. A written
    /// construction has its own one. A construction inside an annotation declaration's default is
    /// evaluated at every construction that omits that element, so it has theirs, and none when no
    /// construction in this source uses that default.
    pub scopes: Vec<Option<TypeName>>,
    /// Whether this construction came from an external dependency annotation rather than a module
    /// declaration whose selected constructor is recorded in `module_constructions.selected`.
    pub external: bool,
}

/// kotlinc's `WithIndexLoopHeader` over a counted loop: each iteration binds the index, steps the
/// index when the loop counts its own, then binds the element.
#[derive(Clone, Debug, PartialEq)]
pub struct IrLoopIndex {
    /// The index's `var index = 0` declaration. A backend whose counter starts at constant `0` and
    /// steps by `1` uses this slot as that counter instead of declaring a second one.
    pub declaration: ExprId,
    /// A block of the declarations that read the index, opening each iteration.
    pub bindings: ExprId,
    /// Whether the source binds the element. A loop that does not binds no loop variable.
    pub element_bound: bool,
    /// A block of the declarations that copy the bound element.
    pub element_copies: ExprId,
}

/// An IR expression node (a subset of Kotlin IR's `IrExpression` hierarchy). Operands reference
/// other expressions by `ExprId` into the arena.
#[derive(Clone, Debug)]
pub enum IrExpr {
    Const(IrConst),
    /// A checked expression whose semantic type is the non-null bottom type, while its producer has
    /// a target-level value-returning path. Backends consume `completion` after emitting `producer`;
    /// they must not reconstruct bottom semantics from the producer's syntax or logical-type tables.
    BottomValue {
        producer: ExprId,
        completion: IrBottomValueCompletion,
    },
    /// A frontend-selected semantic operation. Backend realization consumes the stable declaration
    /// identity; it must not repeat lookup, overload selection, or argument mapping.
    Checked(Box<IrCheckedOperation>),
    /// Checked Kotlin callable-reference identity plus a fully lowered common invocation adapter.
    /// Unlike [`IrExpr::Lambda`], this preserves declaration-based equality and reflection without
    /// selecting a platform carrier in common lowering.
    CallableReference(Box<IrCallableReference>),
    /// A class-literal constant — `ldc class <internal>` (a `java.lang.Class`). Used e.g. for the
    /// `PropertyReference0Impl(Class, …)` argument in delegated-property setup. `internal = None`
    /// is the current-facade sentinel for places lowered before the facade name is known.
    ClassConst {
        internal: Option<TypeName>,
    },
    /// Kotlin `KClass` literal. An unbound literal carries its resolved classifier; a bound literal
    /// carries the checked value whose runtime class is requested. The backend chooses the platform
    /// class-token and reflection representation without repeating frontend lookup.
    KClassLiteral {
        classifier: Option<Ty>,
        value: Option<ExprId>,
        /// The literal names a type parameter (`T::class`). Inlining may substitute a primitive
        /// for it, which still denotes the boxed class token rather than the primitive one.
        type_argument: bool,
    },
    /// Backend-neutral reflection value passed to local delegated-property conventions.
    LocalPropertyReference(IrLocalPropertyReference),
    /// One checked local delegated-property access. Its selected call template and source lifting
    /// provenance live in `IrFile::local_delegate_plans`; a target chooses the physical helper.
    LocalDelegateAccess(IrLocalDelegateAccess),
    /// Checked Kotlin singleton value. Its classifier is the semantic identity selected by the
    /// frontend; a backend decides how that singleton is stored on its target platform.
    SingletonValue {
        classifier: TypeName,
    },
    /// Read a value parameter / variable by its declaration index.
    GetValue(u32),
    /// Assign to a variable (`IrSetValue`).
    SetValue {
        var: u32,
        value: ExprId,
    },
    /// A call to a function/constructor/operator/stdlib intrinsic (`IrCall`). The `callee` is a
    /// resolved [`Callee`]: a local function, or an intrinsic identified by Kotlin FqName that each
    /// backend maps to its platform (`kotlin.plus`, `kotlin.io.println`, …). This single node
    /// expresses every call — there is no dedicated node per stdlib operation.
    Call {
        callee: Box<Callee>,
        dispatch_receiver: Option<ExprId>,
        args: Vec<ExprId>,
    },
    /// A placeholder a compiler-extension plugin must specialize before emit. Core lowering produces
    /// it generically, without plugin-specific ABI details, and the plugin rewrites this arena slot into
    /// concrete IR in its body phase. `exprs` are already-lowered operands, `data` carries resolved
    /// name ids; the meaning of both is private to the named plugin. A node that survives to emit is
    /// declined by `jvm_can_emit`.
    PluginPlaceholder {
        /// Which plugin specializes this node.
        plugin: &'static str,
        /// The plugin-specific operation.
        kind: &'static str,
        /// Already-lowered operand expressions, in a plugin-defined order.
        exprs: Vec<ExprId>,
        /// Resolved name ids the plugin needs.
        data: Vec<TypeName>,
        /// Resolved semantic types the plugin needs. Kept separately from names so generic
        /// arguments and nullability remain semantic data across the plugin boundary.
        types: Vec<Ty>,
    },
    /// `IrReturn` from the enclosing function.
    Return(Option<ExprId>),
    /// `IrBlock` — a sequence of statements; value is the last expression (or Unit).
    Block {
        stmts: Vec<ExprId>,
        value: Option<ExprId>,
    },
    /// `IrWhen` — branches of (condition → result); the AST `if`/`when` lower here. `else` is the
    /// branch with a `None` condition.
    When {
        branches: Vec<(Option<ExprId>, ExprId)>,
        /// The source form the node realizes: kotlinc's IR keeps it as the `when`'s origin.
        origin: IrWhenOrigin,
    },
    /// `IrTypeOperatorCall` — `is`/`!is`/`as`/`as?`/implicit casts/coercions. Build with
    /// [`IrExpr::type_op`]; a pattern names the fields it reads and ends in `..`.
    TypeOp {
        op: IrTypeOp,
        arg: ExprId,
        type_operand: Ty,
        /// What a cast checks at run time when `type_operand` is a type parameter: its erasure,
        /// recorded by the checker. `None` for every other operation.
        erased: Option<Ty>,
        /// A subtype operand the KLIB already accepts directly, coerced for execution.
        klib_operand_coercion: bool,
        /// A cast whose operand type and target erase to one classifier, as the checker planned:
        /// it changes only type arguments or nullability. `false` for every other operation.
        same_erased_upper_bound: bool,
        /// A coercion whose operand type is already a subtype of the target, or a written cast
        /// whose operand class already is (nullability aside), as the checker proved.
        upcast: bool,
        /// A cast the type flow itself proved: the checker narrowed the operand to `type_operand`
        /// because a test or assignment that dominates this use already established it, so the
        /// value cannot fail the check. A backend that must keep the check for JVM verification may
        /// ignore the fact; one with no verifier (Native) skips the run-time test.
        flow_proven: bool,
        /// A declaration-result coercion whose value the checker consumes as another conversion
        /// (a widening to the nullable type) or as a suspension point's result, so that no
        /// `kotlin.Number` read applies to it: the checker selected none for the type the value
        /// is consumed at.
        leaves_number_read: bool,
        /// The type flow narrowed a written cast's operand read to, when the checker proved one:
        /// kotlinc keeps that implicit cast as the operand, and a backend whose representation
        /// changes with it snapshots the operand for the null check instead of reading it again.
        narrowed_operand: Option<Ty>,
        /// The parameter names the cast target's function types were written with, recorded by
        /// the checker for the `null cannot be cast` message. `None` when none was written.
        parameter_names: Option<Box<CastParameterNames>>,
        /// What the operation checks on each KLIB platform, recorded by
        /// [`IrFile::record_klib_checks`].
        klib: IrKlibChecks<IrTypeCheck>,
    },
    /// `IrWhile` loop. `update` (if present) runs after `body` each iteration, at the `continue`
    /// target — it carries a `for`-loop's increment so `continue` advances the loop rather than
    /// skipping it. A plain `while` has `update: None` (then `continue` re-tests `cond`). `post_test`
    /// ⇒ a `do…while` (the body runs once before `cond` is first tested).
    While {
        cond: ExprId,
        body: ExprId,
        update: Option<ExprId>,
        post_test: bool,
        label: Option<String>,
        /// The loop is an inline-return frame: lowering built it around a template whose own
        /// returns became the loop's exits, and its body evaluates that template first
        /// ([`IrFile::inline_return_frame_body`]).
        inline_return_frame: bool,
    },
    /// `break` — exit the innermost enclosing loop, or the loop carrying `label` (`break@outer`).
    /// `inline_return` is `true` when lowering built this break to replace a `return` leaving an
    /// inline-return frame, and `false` for a source loop `break` or synthetic fallthrough exit.
    Break {
        label: Option<String>,
        inline_return: bool,
    },
    /// Store `value` as the result of the enclosing inline-return frame `frame`, from a lambda body
    /// nested inside it. That body numbers its values separately, so it names the frame, never the
    /// frame's result value. See [`IrFile::inline_return_frames`].
    SetFrameResult {
        frame: String,
        value: ExprId,
    },
    /// `continue` — jump to the innermost enclosing loop's `update`/condition (or the labeled loop's).
    Continue {
        label: Option<String>,
    },
    /// A local variable declaration (`IrVariable`), value optional (`lateinit`).
    Variable {
        index: u32,
        ty: Ty,
        init: Option<ExprId>,
        /// `true` for a NAMED source variable (`val x = …`, a destructuring component, a loop
        /// variable); `false` for a compiler-introduced temp (elvis/safe-call materialization,
        /// suspension hoists). The suspend state machine spills every named reference variable in
        /// scope at a suspension point (kotlinc's rule — liveness-irrelevant), but a temp only by
        /// LIVENESS: kotlinc holds those values on the operand stack, which is empty across a
        /// suspension unless the value is still needed.
        named: bool,
    },
    /// Built-in operator over primitive operands, with checked zero-divisor and operator provenance.
    PrimitiveBinOp {
        op: IrBinOp,
        lhs: ExprId,
        rhs: ExprId,
        zero_divisor: Option<ZeroDivisorCheck>,
        source_operator: bool,
    },
    /// Source `==`/`!=` whose mode was fixed by checking. Inlining copies `mode` unchanged; a
    /// backend realizes it and does not choose IEEE versus structural equality from the operand
    /// storage types substitution may have produced.
    Equality {
        op: IrBinOp,
        mode: EqualityMode,
        lhs: ExprId,
        rhs: ExprId,
    },
    /// Built-in numeric unary negation.
    PrimitiveNeg {
        operand: ExprId,
        ty: Ty,
    },
    /// A Kotlin string template `"a${x}b"` as an ordered list of parts (string constants + interpolated
    /// values, with empty constant chunks dropped). The JVM backend emits it as kotlinc does: a single
    /// part → `String.valueOf(part)`; multiple parts → one `StringBuilder` with a typed `append` per part
    /// and a final `toString()` (vs the old `String.plus` chain, which made one StringBuilder per `+`).
    StringConcat(Vec<ExprId>, IrConcatForm),
    /// Read a PROPERTY of `owner` — the Kotlin operation, with no accessor in it. A property is a
    /// declaration, not a method: `Dispatchers.IO` names the property `IO` on `kotlinx/coroutines/
    /// Dispatchers`, and there is no `getIO` anywhere in the language. HOW the read is realized — a field
    /// load, an instance accessor, a receiverless static accessor, a `@JvmName`-spelled or value-class-
    /// mangled one — is the target's business, derived by the backend from the owner's declaration. The
    /// node is the same whatever the owner is (this file, a sibling file, the classpath) and whatever the
    /// receiver is; there is no per-origin property node. `ty` is the property's LOGICAL Kotlin type; a
    /// realization whose physical result is erased/boxed is bridged to it by the backend. `receiver` is
    /// the value the property is read on, and stays an expression the program evaluates even when the
    /// realization takes no receiver.
    PropertyRead {
        /// Dispatch receiver for an instance property. Receiver-less classifier/top-level
        /// properties use `None`; that semantic shape does not prescribe a static field or method.
        receiver: Option<ExprId>,
        owner: TypeName,
        name: String,
        ty: Ty,
        /// Semantic owner shape selected by resolution. A JVM backend normally reads this from the
        /// compiled declaration, but a sibling source file has no classfile in the shared classpath yet.
        interface: bool,
        /// Stable identity assigned by [`IrFile::add_expr`]. Backend passes can move/clone an operation
        /// into a new expression slot; this identity follows the node so side-table realization facts do
        /// not accidentally remain attached to the obsolete arena index.
        operation: Option<u32>,
        /// Position in `owner`'s `properties` of a compiler-generated member's declaration.
        declaration: Option<u32>,
    },
    /// Write a property. `ty` is the source type that the assigned value is bridged to. Physical
    /// storage or accessor realization is selected only by the target backend.
    PropertyWrite {
        receiver: Option<ExprId>,
        owner: TypeName,
        name: String,
        value: ExprId,
        ty: Ty,
        interface: bool,
        operation: Option<u32>,
    },
    /// Follow one language-level enclosing-instance edge of an `inner` classifier. Checked FIR has
    /// already selected the exact classifier path; this node preserves one edge without choosing a
    /// storage layout. A JVM backend may realize it with `this$0`, while another target may use a
    /// closure/environment link or no physical field at all.
    EnclosingInstance {
        receiver: ExprId,
        inner: TypeName,
        outer: TypeName,
    },
    /// Read an instance field (`IrGetField`): `receiver.<fields[index]>` of class `class`.
    GetField {
        receiver: ExprId,
        class: ClassId,
        index: u32,
    },
    /// The RAW value of a `lateinit` backing field, WITHOUT the throw-if-null guard every ordinary
    /// read of one carries. Exists so `::prop.isInitialized` can test the field a normal read would
    /// reject; lowering compares it against null, which is what kotlinc emits (no reflection, no
    /// `KProperty` value).
    LateinitInitialized {
        receiver: ExprId,
        class: ClassId,
        index: u32,
    },
    /// Write an instance field (`IrSetField`): `receiver.<fields[index]> = value` (statement).
    SetField {
        receiver: ExprId,
        class: ClassId,
        index: u32,
        value: ExprId,
    },
    /// Read a top-level (module) property — `statics[index]`, a static field on the file facade.
    GetStatic(u32),
    /// Write a top-level (module) property — `statics[index] = value` (statement).
    SetStatic {
        index: u32,
        value: ExprId,
    },
    /// Construct an instance (`IrConstructorCall`) of `class` with constructor `args` (in field order).
    /// Construct a class: `new <internal>; dup; <args>; invokespecial <init>`. The owner is named by
    /// `internal` — resolve the in-IR class (`classes.get`/`class_info_name`) only where a consumer needs
    /// its `ClassId`; a name with no in-IR class is an external (classpath or other-module-file)
    /// construction. This is the SOLE construction node — there is no cp/module/local variant split.
    ///
    /// The constructor descriptor comes from exactly one source, checked in order:
    /// - `ctor_desc: Some(d)` — a verbatim JVM descriptor for a classpath construction whose signature
    ///   krusty does not model as `Ty`s (erased/library types). Wins; `ctor_params` is then ignored.
    /// - else the owner is an in-IR class — `ctor_params: None` selects its primary constructor (descriptor
    ///   derived from the class, after the value-class pass), `Some(types)` a secondary with that list.
    /// - else (an other-file/module class not in this IR) — `ctor_params: Some(types)` gives the parameter
    ///   types krusty builds the descriptor from.
    New {
        internal: TypeName,
        /// Supplied constructor operands in declaration order. Omitted defaulted parameters are
        /// absent; `defaults` identifies their source-value ordinals.
        args: Vec<ExprId>,
        ctor_params: Option<Vec<Ty>>,
        /// The selected constructor declaration's own parameter types, operand for operand with
        /// `args` (an inner class's outer instance and the leading context parameters included),
        /// before any call-site substitution: `Holder<T>(T)` called as `Holder(Money(7))` keeps
        /// `T` here while `ctor_params` says `Money`. A construction a phase synthesized may carry
        /// only one of the two: only `ctor_params` when the phase has no checked declaration, or
        /// only these when it names the constructor from its declaration (a suspend lambda's
        /// state machine).
        declared_params: Option<Box<[Ty]>>,
        ctor_desc: Option<Box<str>>,
        /// Exact dependency constructor declaration awaiting target realization. Mutually exclusive
        /// with `ctor_desc`; source/module constructions leave it absent.
        external_target: Option<crate::fir::ExternalCallableId>,
        /// Omitted source-value parameter ordinals. A backend chooses its own default-call
        /// convention; common IR contains no placeholders, masks, or marker operands.
        defaults: Box<[u32]>,
        /// Leading semantic operands that are not source value parameters, such as an inner-class
        /// outer receiver or local-class captures. Default ordinals begin after this prefix.
        default_prefix_count: u32,
    },
    /// A virtual call to a class method `methods[index]` of `class` on `receiver`; `args[i] = None`
    /// takes parameter `i`'s default, and `type_arguments` records the call's checked arguments.
    MethodCall {
        class: ClassId,
        index: u32,
        receiver: ExprId,
        args: Vec<Option<ExprId>>,
        type_arguments: Box<[Ty]>,
    },
    /// Read a checked enum entry constant; `self_receiver` preserves a direct enclosing receiver.
    EnumEntry {
        classifier: TypeName,
        name: Box<str>,
        self_receiver: Option<ExprId>,
    },
    /// Read a static field holding a singleton instance (Kotlin IR's `IrGetObjectValue`):
    /// `getstatic <owner>.<field>:L<ty>;`. An `object`'s `INSTANCE` (`owner == ty`), or a
    /// `companion`'s `Companion` field on the outer class (`owner` = outer, `ty` = companion).
    StaticInstance {
        owner: ClassId,
        ty: ClassId,
        field: &'static str,
    },
    /// Read a static field of a CLASSPATH class by name — `getstatic owner.name:descriptor`. Used for a
    /// classpath `object` referenced as a value (`EmptyCoroutineContext` → `getstatic kotlin/coroutines/
    /// EmptyCoroutineContext.INSTANCE:Lkotlin/coroutines/EmptyCoroutineContext;`). Unlike `StaticInstance`
    /// (a user `ClassId`) and `GetStatic` (a facade statics index), this names an external owner directly.
    ExternalStaticField {
        owner: TypeName,
        name: String,
        descriptor: String,
    },
    /// Call a static method of a class (`Enum.values()`, `Enum.valueOf(s)`).
    EnumValues {
        classifier: TypeName,
    },
    EnumValueOf {
        classifier: TypeName,
        arg: ExprId,
        /// Which of the two declarations that spell this lookup the checker selected. They are not
        /// interchangeable: one is the classifier's own member, the other the standard library's
        /// INLINE top-level function, and a consumer that records source positions attributes an
        /// inline expansion to its call site rather than to a dispatch.
        declaration: EnumValueOfDeclaration,
    },
    EnumEntries {
        classifier: TypeName,
    },
    /// Run class initialization steps here in a shared initialization body.
    RunClassActivation(Box<[IrClassActivationStep]>),
    /// One constant of `classifier` being built by [`crate::backend::enums`]: `construction`, a
    /// `New` of the enum or of the constant's body subclass, with `kotlin.Enum`'s `name` and
    /// `ordinal` storage holding these values before any constructor runs. A target owns that
    /// storage; the shared lowering owns when and in which order constants are built.
    ///
    /// `published` is the static slot that already holds the constant's [`IrExpr::EnumAllocation`]
    /// when the target publishes constants before constructing them: the construction then
    /// initializes that object instead of allocating its own. `None` when it allocates.
    EnumConstant {
        classifier: TypeName,
        name: Box<str>,
        ordinal: u32,
        construction: ExprId,
        published: Option<u32>,
    },
    /// A constant of `classifier` allocated and nothing more: an instance of `instance` (the enum,
    /// or the constant's body subclass) whose fields hold their zero values, whose `kotlin.Enum`
    /// storage is unset, and whose constructor has not run. Its [`IrExpr::EnumConstant`] later
    /// constructs it in place.
    EnumAllocation {
        classifier: TypeName,
        instance: TypeName,
    },
    /// The one `EnumEntries` list of `classifier` over `values`, a fresh array of its constants in
    /// declaration order. Built once by the enum's initializer ([`crate::backend::enums`]).
    EnumEntriesList {
        classifier: TypeName,
        values: ExprId,
    },
    /// `classifier.valueOf(name)` found no constant of that name: Kotlin throws
    /// `IllegalArgumentException`. Value type `Nothing`.
    NoSuchEnumConstant {
        classifier: TypeName,
        name: ExprId,
    },
    /// JVM `MappedEnumWhenLowering`: the switch key of `subject`'s entry, read from the emitting
    /// class's `$WhenMappings` table for `classifier` at `subject`'s runtime ordinal. Value type:
    /// `Int`. `registrations` are the table entries this subject `when` (and every subject `when`
    /// nested in it) claims, in kotlinc's visiting order; see [`EnumSwitchRegistration`].
    /// `source_order` is the source `when`'s start offset ([`IrFile::start_offset`]), which
    /// places these claims among the other claims of the class the backend emits it in.
    EnumSwitchOrdinal {
        classifier: TypeName,
        subject: ExprId,
        registrations: Box<[EnumSwitchRegistration]>,
        source_order: Option<u32>,
    },
    /// The `$WhenMappings` key of one enum entry in the emitting class's table. Value type: `Int`.
    EnumSwitchKey {
        classifier: TypeName,
        name: Box<str>,
    },
    /// A reified-type-parameter CLASS placeholder inside an EMITTED `inline fun <reified T>` body:
    /// `Intrinsics.reifiedOperationMarker(4, name)` followed by the ERASED class constant — the
    /// pattern every splicer (kotlinc's and krusty's) patches with the call-site class at inline
    /// time. Value type: `java.lang.Class`.
    ReifiedClassMarker {
        name: String,
        erased: TypeName,
        /// Whether the checked expression produces Kotlin `KClass` rather than the raw platform
        /// class token. The JVM marker pair itself always materializes `java.lang.Class`; this flag
        /// retains the original expression's result representation for the backend wrapper.
        kclass: bool,
    },
    /// The JVM marker and erased placeholder of a reified type operation in a compiled inline body.
    ReifiedTypeOp {
        op: IrTypeOp,
        arg: ExprId,
        name: String,
        erased: TypeName,
    },
    /// A lambda literal — emitted as `invokedynamic` + `LambdaMetafactory`. `impl_fn` is the
    /// synthesized static method holding the body; `captures` are the free-variable values bound into
    /// the call site (empty = non-capturing). `sam` is `None` for a plain Kotlin lambda (target
    /// `kotlin/jvm/functions/Function{arity}.invoke`) or contains the exact checked functional-
    /// interface declaration selected by the frontend. Platform descriptors are derived by the
    /// backend from that semantic declaration shape.
    /// `inline_body` is the lambda's *value-producing* body form (no synthetic `return`), emitted
    /// directly when the lambda is inlined into a stdlib `inline fun` splice — so a user `return` in the
    /// lambda becomes a real return from the *enclosing* method (correct non-local return). `None` for a
    /// callable reference (`::foo`), which has no inlinable body.
    Lambda {
        impl_fn: u32,
        arity: u8,
        captures: Vec<ExprId>,
        sam: Option<Box<IrSamTarget>>,
        inline_body: Option<ExprId>,
    },
    /// The `kotlin.Unit` singleton value (`IrGetObjectValue` of `Unit`). On the JVM, `getstatic
    /// kotlin/Unit.INSTANCE:Lkotlin/Unit;` — what a `Unit`-returning lambda body yields so its
    /// `FunctionN.invoke` returns an `Object`. Another backend realizes the unit value differently.
    UnitInstance,
    /// The result of a callable whose body ends without producing one: a lambda whose last
    /// expression reads a `Nothing` value, which kotlinc drops. The backend completes it with its
    /// own default result for the callable's physical return.
    NoResult,
    /// The enclosing suspend function's own `Continuation` — the receiver bound to the lambda parameter
    /// of `suspendCoroutineUninterceptedOrReturn { c -> … }`. Common lowering emits this placeholder;
    /// the CPS pass rewrites it to the real continuation value once the trailing `Continuation`
    /// parameter exists. It must never survive to the emitter.
    CurrentContinuation,
    /// A debugger frame boundary opened by an inline expansion. It is not a value: no code reads
    /// it, and it allocates no common-IR local. The callee is recorded in `value_names` and the
    /// role in `debug_local_provenance`. A backend that emits debug locals materializes the slot,
    /// the zero store, and the name.
    InlineFrameMarker,
    /// The operand of a parameter a call leaves to its callee's default, in the full parameter
    /// frame a default-argument entry takes. The entry overwrites it before any code reads it, so
    /// it carries no value: each backend realizes it as the zero of `ty`'s carrier. It is a node
    /// of its own because a null constant cannot stand for every carrier, such as a value class.
    AbsentArgument {
        ty: Ty,
    },
    /// Invoke a function value via `FunctionN.invoke` (or `owner.invoke` when recorded).
    /// `params` retains semantic Kotlin parameter types through carrier lowering so adapters
    /// distinguish equal carriers (`UInt` vs `Int`); the `Object` result narrows to `ret`.
    InvokeFunction {
        func: ExprId,
        args: Vec<ExprId>,
        params: Vec<Ty>,
        ret: Ty,
        owner: Option<TypeName>,
        /// The invocation is an `@InlineOnly` expansion's call of a function-typed caller local.
        /// The reference compiler's call took that local as an argument it could not place in
        /// place, which leaves a stray argument-end marker in the method.
        stray_argument_end: bool,
    },
    /// A not-null assertion: yields `operand`, throwing if it is null. `check` says whether the
    /// source wrote it (`operand!!`) or it guards a Java value committed to a declared non-null
    /// type. Every pass treats them alike; only the emitted intrinsic and the `-X` option that
    /// removes the implicit ones differ.
    NotNullAssert {
        operand: ExprId,
        check: NullCheck,
    },
    /// A `lateinit` read: yields `operand`, throwing `UninitializedPropertyAccessException(name)` if it
    /// is still null. Emitted as `<operand>; dup; ifnonnull L; ldc name;
    /// invokestatic Intrinsics.throwUninitializedPropertyAccessException; L:` — the same guard the
    /// member-field lateinit read uses, here for a `lateinit var` LOCAL slot read.
    LateinitCheck {
        operand: ExprId,
        name: String,
    },
    /// Read the checker-selected static field holding a singleton:
    /// `getstatic <owner>.<field>:L<ty>;`. The owner and field type are semantic classifier identities;
    /// this works for both module and dependency singletons without reconstructing storage.
    ExternalStaticInstance {
        owner: TypeName,
        ty: TypeName,
        field: String,
    },
    /// A `kotlin/jvm/internal/Ref$XxxRef` holder boxing a mutable local that a closure captures: a
    /// new `Ref$IntRef`/`Ref$ObjectRef`/… whose `element` field is initialized to `init`, or keeps
    /// the field's default for a declaration without an initializer. `elem` is
    /// the boxed value's type (selects the `Ref` subclass + the `element` field descriptor). Evaluates
    /// to the holder, so it's the initializer of the local that holds the box.
    RefNew {
        elem: Ty,
        init: Option<ExprId>,
    },
    /// Read a boxed mutable local: `holder.element` (`getfield Ref$XxxRef.element`).
    RefGet {
        holder: ExprId,
        elem: Ty,
    },
    /// Write a boxed mutable local: `holder.element = value` (`putfield`), evaluating to `value`.
    RefSet {
        holder: ExprId,
        elem: Ty,
        value: ExprId,
    },
    /// `throw operand` — throws the (Throwable) value; control never falls through (`Nothing`).
    Throw {
        operand: ExprId,
    },
    /// A `vararg` argument at a call site (Kotlin IR's `IrVararg`): the spread/listed elements and
    /// their element type. The JVM backend packs them into an array; another backend may differ.
    Vararg {
        /// The whole array type (`kotlin/IntArray`, `kotlin/Array<Int>`, `kotlin/Array<String>`), NOT the
        /// bare element — the JVM emitter derives the element + `newarray`/`anewarray` (and boxing of a
        /// `kotlin/Array<Int>` = `Integer[]`) from it via `ir_ty_to_jvm`. The element alone is ambiguous
        /// (`Obj("kotlin/Int")` is both a primitive `IntArray` element and a boxed `Array<Int>` element).
        array_type: Ty,
        /// Parallel to `elements`; a set entry contributes an array rather than one scalar element.
        spreads: Vec<bool>,
        elements: Vec<ExprId>,
        /// Where a spread's elements are taken when the array is filled, after the last element,
        /// rather than when the spread is reached ([`IrFile::record_klib_checks`]).
        spreads_read_when_filled: IrKlibChecks<bool>,
    },
    /// Allocate an uninitialized array of `size` elements (`anewarray` for a reference element,
    /// `newarray` for a primitive) — the sized constructor `Array<T>(n) { … }` / `arrayOfNulls<T>(n)`
    /// fills it afterwards. (`Vararg` is the *literal* form with a statically-known element list.)
    NewArray {
        /// The whole array type — see [`IrExpr::Vararg::array_type`].
        array_type: Ty,
        size: ExprId,
    },
    /// `try { body } catch (e: E) { … } … [finally { f }]`. `result` is the value type (`Unit` when
    /// used as a statement). Each catch binds the exception to a value index and runs its body. A
    /// `finally` block runs on every exit (normal, each catch, and an uncaught exception via a
    /// catch-all that re-throws); it is emitted (inlined) at each.
    Try {
        body: ExprId,
        catches: Vec<IrCatch>,
        finally: Option<ExprId>,
        result: Ty,
    },
    /// Anonymous super-constructor operand evaluated at the construction site. Constructor
    /// finalization binds `slot` to the synthetic constructor parameter. Emission does not
    /// interpret this node.
    ForwardedSuperArgument {
        slot: u32,
    },
}

/// A function/method declaration (`IrFunction`).
#[derive(Clone, Debug)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The body expression (typically an `IrBlock`), or `None` for abstract/external.
    pub body: Option<ExprId>,
    pub is_static: bool,
    /// `Some(class internal)` for an instance method — `this` is value index 0, params follow.
    pub dispatch_receiver: Option<TypeName>,
    /// Per-parameter `Some(name)` when the backend should guard it with a non-null assertion at method
    /// entry (`Intrinsics.checkNotNullParameter` on the JVM) — non-null reference parameters of a
    /// visible (non-private) function. Empty for synthesized methods (no guards). Parallel to `params`.
    pub param_checks: Vec<Option<IrParameterCheck>>,
}

/// One primary-constructor parameter of an [`IrClass`], in declaration order: its type, storage,
/// null check and capture travel together so they cannot desync.
#[derive(Clone, Debug)]
pub struct IrCtorArg {
    /// Source parameter name. Synthetic constructor parameters have no name.
    pub name: Option<String>,
    /// Exact source role for a classifier context parameter. `None` means an ordinary or
    /// compiler-generated constructor argument; targets must not infer this from `name`.
    pub context_kind: crate::types::ContextParameterKind,
    /// The parameter type (carries declared nullability — a nullable value-class param erases like its
    /// field).
    pub ty: Ty,
    /// Declared source-level type before storage/JVM erasure (`None` for synthetic parameters), so
    /// metadata keeps `KClass<T>` rather than the erased `KClass<Any>` the constructor stores.
    pub declared_ty: Option<Ty>,
    /// `true` ⇒ stored to a field (`field_index`); `false` ⇒ a plain parameter, only a local in
    /// `<init>` for property initializers and `init` blocks.
    pub is_field: bool,
    /// Exact backing-field index for a property/capture constructor parameter. This cannot be derived
    /// from parameter or field order: interface-delegation storage may precede a source property, and
    /// lexical captures form a distinct constructor prefix. `None` for a plain parameter and for older
    /// synthesized layouts that deliberately use their complete leading field list.
    pub field_index: Option<u32>,
    pub has_default: bool,
    /// A `vararg` primary-ctor parameter — class `@Metadata` emits `ValueParameter.vararg_element_type`
    /// (f4) so a consumer admits element-form/omitted arguments instead of demanding a literal array.
    pub is_vararg: bool,
    pub type_param: Option<u32>,
    /// `Some(name)` for a non-null reference param the backend guards at `<init>` entry; `None` for a
    /// primitive, nullable or type-parameter param and for synthetic ones (`this$0`, captures).
    pub check: Option<String>,
    /// 1-based ordinal among an anonymous object's forwarded super-constructor parameters.
    /// `None` for every source parameter and for every other synthetic parameter. Kotlin metadata
    /// does not list this parameter; the JVM local-variable table names it `$super_call_param$N`.
    pub anonymous_super_forward: Option<u32>,
    /// The captured value a local or anonymous class's synthetic constructor prefix carries.
    pub capture: Option<IrConstructorCapture>,
    /// Why this parameter exists. An enclosing instance is selected by
    /// [`IrCtorParameterProvenance::EnclosingInstance`], not by the lack of a name.
    pub provenance: IrCtorParameterProvenance,
    /// Semantic closure coordinate of a capture parameter. Absent for source parameters and for
    /// the enclosing instance, whose role is [`IrCtorParameterProvenance::EnclosingInstance`].
    pub capture_identity: Option<crate::fir::ClassCaptureIdentity>,
}

/// The executable scope a local, anonymous or generated class is declared in. A backend realizes it
/// as its own enclosure record (the JVM's `EnclosingMethod`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrEnclosure {
    /// A function body, or a local function's own function.
    Function(FunId),
    /// A function's default-argument stub (`$default`).
    DefaultFunction(FunId),
    /// The body of an `@IntroducedAt` overload of an inline function: its own method, named like
    /// the function and taking the parameters the overload keeps. `wrapper` indexes the function's
    /// [`FunctionFacts::version_wrappers`].
    VersionWrapper { function: FunId, wrapper: u32 },
    /// A suspend lambda's body. Whether the lambda is a scope of its own is the backend's: one it
    /// realizes as a class of its own encloses what the body declares, and otherwise the body's
    /// declarations belong to the scope the lambda is written in (see
    /// [`FunctionFacts::written_in`]).
    Lambda(FunId),
    /// A source property accessor. The common IR keeps the property identity and accessor role;
    /// each backend resolves that pair through its finalized property realization.
    PropertyAccessor {
        property: crate::fir::PropertyId,
        setter: bool,
    },
    /// A source constructor. `ordinal == 0` is the primary declaration and later ordinals are
    /// secondary declarations in source order. Its physical descriptor remains backend-owned.
    Constructor { class: ClassId, ordinal: u32 },
    /// A constructor's default-argument synthetic overload (`ordinal == 0` primary, `> 0`
    /// secondary). Its physical descriptor remains backend-owned.
    DefaultConstructor { class: ClassId, ordinal: u32 },
    /// A top-level property initializer: the file itself.
    File,
    /// A classifier's property initializer or `init` block.
    ClassInitializer(ClassId),
    /// A classifier as a whole rather than any of its code: a class a backend generates for the
    /// classifier's own use, such as an annotation implementation shared by all its instantiations.
    Classifier(ClassId),
}

/// Which compilation unit emits a class's storage, constructors, and dispatch tables.
///
/// A library class has exactly one owner among the dependency support units of a program, though
/// a later unit may still need a final member of it, which no dispatch table reaches. That unit
/// carries the class as [`ClassOwnership::EarlierUnit`]: the declaration facts its members read
/// (fields, type parameters, supertypes) and the final member functions it adds, with the layout,
/// constructors, and every dispatched member left to the unit that owns the class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClassOwnership {
    /// This unit emits the class.
    #[default]
    ThisUnit,
    /// An earlier unit emitted the class; this unit contributes only final member functions.
    EarlierUnit,
}

/// A method of a class overriding an abstract member of an interface a KLIB lowering unit
/// installed in the same file ([`IrClass::installed_interface_overrides`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrInstalledOverride {
    pub implementation: FunId,
    pub overridden: FunId,
}

/// A class/interface/object declaration (`IrClass`). Instance fields come from the primary
/// constructor's `val`/`var` parameters (in order); the constructor stores each.
#[derive(Clone, Debug)]
pub struct IrClass {
    /// Original checked source context; absent for a class with no source declaration.
    pub declaration_context: Option<IrClassDeclarationContext>,
    /// Non-local lexical declaration name retained independently from the class's physical name.
    pub declaration_name: Option<crate::types::ClassifierDeclarationName>,
    pub fq_name: TypeName,
    /// `true` when this classifier comes from a source declaration. Synthesized implementation
    /// classes must not be published as declared nested classifiers in language metadata, even when
    /// their backend name happens to look nested.
    pub is_source_declared: bool,
    /// A classifier the compiler generated for a source declaration (the companion a compiler
    /// plugin gives a class). It is declared with no source file.
    pub is_compiler_generated: bool,
    /// Which dependency support unit emits this class's storage, constructors, and dispatch.
    pub ownership: ClassOwnership,
    /// A source anonymous-object declaration.
    pub is_anonymous_object: bool,
    /// The declaration site of a local classifier lowered from a serialized body, which has no
    /// source naming provenance.
    pub site_name: Option<IrSiteClassName>,
    /// The executable scope a local, anonymous or generated class is declared in, recorded as an
    /// exact identity so a backend realizes enclosure metadata without parsing generated names.
    pub enclosure: Option<IrEnclosure>,
    /// A language-level non-static nested class. Backends consume this declaration property directly;
    /// a synthetic receiver field or its physical name does not imply inner-class semantics.
    pub is_inner_class: bool,
    /// A classifier declared in STATEMENT position. Its name is qualified by the declaration it was
    /// written in, so it contains a `$` that names no class — a local class is not a member of
    /// anything, and the JVM says so with `outer_class_info_index = 0` in its `InnerClasses` entry.
    pub is_local_class: bool,
    /// `@JvmInline value class` — a single-field class represented unboxed (as its one field's type) by
    /// the JVM `jvm::value_classes` IR pass. The IR otherwise treats it as a plain class.
    pub is_value: bool,
    /// A boxed `value class` (`+FullValueClasses`, no `@JvmInline`): an ordinary final, abstract, or
    /// sealed class whose Kotlin declaration is still a value class. Metadata records it as one;
    /// nothing unboxes it.
    pub is_full_value: bool,
    /// `data class` — carried so the metadata emitter can reproduce kotlinc's `IS_DATA` class flag and
    /// its synthesized `componentN`/`copy`/`equals`/`hashCode`/`toString` function metadata.
    pub is_data: bool,
    /// The class a Kotlin script compiles to. Its constructor parameters are stored in fields of
    /// their own, it records its last expression's value, and it has a `main` that runs it.
    pub is_script: bool,
    /// 1-based source line of the class declaration (0 = unknown). The emitter maps the
    /// `LineNumberTable` of synthesized members (ctor/accessors) to this line, as kotlinc does.
    pub decl_line: u32,
    /// 1-based source line where the declaration starts, including annotations (0 = unknown).
    /// kotlinc maps the primary constructor's `super()` call here and its trailing `return` to
    /// [`Self::decl_line`]. These differ when an annotation precedes the class header.
    pub decl_start_line: u32,
    /// 1-based source line where the source declaration ends (0 = unknown). For a class body this
    /// is its closing `}`. Backends use this stable source fact for synthesized fall-through code;
    /// they must not recover it from source text.
    pub decl_end_line: u32,
    /// The source lines of the primary constructor's own declaration and body anchors.
    pub primary_ctor_lines: IrPrimaryCtorLines,
    /// Declared non-`Any` generic upper bounds (`<T: String>` → `("T", String)`), carried verbatim from
    /// the source. Platform-neutral metadata; the JVM value-class pass uses it to erase a value class's
    /// underlying type parameter to its bound (`value class S<T: String>` → `String`).
    pub type_param_bounds: Vec<(String, Ty)>,
    /// ALL declared generic type-parameter names in order (`class C<A, B>` → `["A","B"]`), including
    /// those with only the implicit `Any` bound (unlike [`type_param_bounds`], which lists only non-`Any`
    /// bounds). Empty for a non-generic class.
    pub type_params: Vec<String>,
    /// Semantic identities captured from enclosing generic declarations. These are available to
    /// member metadata but are not declarations of this class. Kotlin metadata assigns them IDs
    /// before this class's own parameters (an inner `U` is id 1 when outer `T` is id 0).
    pub captured_type_params: Vec<String>,
    pub supertypes: Vec<Ty>,
    /// How many of the interfaces among [`Self::supertypes`] the declaration lists before its
    /// superclass. kotlinc orders inherited fake overrides by supertype declaration order.
    pub interfaces_before_superclass: u32,
    /// Instance fields. The first `ctor_param_count` are the primary-constructor parameters (stored
    /// directly from args, in order); any after them are class-body properties initialized by `init_body`.
    /// The properties this class declares — the DECLARATION, alongside the backing `fields` that store
    /// them and (for now) the accessor methods the front end still synthesizes into `methods`.
    pub properties: Vec<IrProperty>,
    pub fields: Vec<IrField>,
    /// How many leading `fields` are property constructor parameters (`val`/`var`) — the rest are body
    /// properties. NOTE: this is the count of constructor params that BACK A FIELD, not the total
    /// constructor arity (a non-`val`/`var` parameter is an argument only, no field) — see `ctor_args`.
    pub ctor_param_count: u32,
    /// Compiler-supplied parameters leading every constructor body: enclosing instances and lexical
    /// captures. They are a language-level closure layout, not source value parameters, so they stay
    /// out of constructor metadata and default-mask ordinals. The first `constructor_prefix_count`
    /// entries of `ctor_args` describe their common-IR types and storage.
    pub constructor_prefix_count: u32,
    /// ALL primary-constructor parameters in declaration order (each an [`IrCtorArg`] with type,
    /// `is_field`, and optional null-check name). Empty for synthesized/enum/object classes (then the
    /// constructor arity is `ctor_param_count`).
    pub ctor_args: Vec<IrCtorArg>,
    /// User annotations on each primary-constructor parameter, parallel to `ctor_args`. Empty when no
    /// parameter carries one (every synthesized class). Kept off [`IrCtorArg`] so the many synthesized
    /// constructors that build one stay unchanged. An annotation reaches this list only when Kotlin's
    /// use-site defaulting puts it on the PARAMETER rather than the property or the backing field.
    pub ctor_param_annotations: Vec<DeclarationAnnotations>,
    /// Constructor body run after `super(…)`: an effect `Block` lowered with `this` = value 0 and the
    /// constructor parameters as values `1..=N`. When [`explicit_param_stores`] is set it BEGINS with the
    /// `val`/`var` param→field stores (the desugared primary-constructor sugar); it also carries body-
    /// property initializers (`SetField`) and `init { … }` blocks. `None` when there's nothing to run.
    pub init_body: Option<ExprId>,
    /// Explicit `(constructor parameter index, field index)` stores that must run before the superclass
    /// constructor. This is semantic constructor-order metadata: the JVM backend must not infer it from
    /// a synthetic field spelling or assume the target is a leading property field. Language-level inner
    /// classes, the values a local class or anonymous object captures, generated state machines, and
    /// the constructor properties of a full value class each require such a store.
    pub pre_super_param_fields: Vec<(u32, u32)>,
    /// `true` when `init_body` already stores the primary-constructor `val`/`var` params (and inner
    /// `this$0`) to their fields — the desugared form. The JVM backend then must NOT auto-store them (it
    /// would double-store). `false` for synthesized classes that still rely on the backend's implicit
    /// param→field store.
    pub explicit_param_stores: bool,
    /// Instance methods — `FunId`s into `IrFile.functions` (each with `dispatch_receiver = Some`).
    /// `IrExpr::MethodCall` names one by position: insert or reorder through
    /// `IrFile::rearrange_class_methods`, remove through `IrFile::detach_class_method`.
    pub methods: Vec<FunId>,
    /// The members of interfaces a KLIB lowering unit installed that methods of this class
    /// override. Neither end has a declaration identity, so the edge names both functions.
    pub installed_interface_overrides: Vec<IrInstalledOverride>,
    pub is_interface: bool,
    /// `true` for a source `fun interface`. This is a language-level classifier fact carried through
    /// IR so emitted Kotlin metadata preserves SAM eligibility for dependent modules.
    pub is_fun_interface: bool,
    /// `true` for a Kotlin `annotation class`. Emitted as a JVM annotation INTERFACE (`ACC_ANNOTATION|
    /// ACC_INTERFACE|ACC_ABSTRACT`, extends `java/lang/annotation/Annotation`, one abstract accessor per
    /// member named after the property — from `fields`). NOT a plain class.
    pub is_annotation: bool,
    /// `Some(annotation_interface_internal)` for a synthetic annotation implementation
    /// (`…$annotationImpl$A$0`), carrying the annotation members in order so the backend emits
    /// per-member accessors plus `equals`/`hashCode`/`toString`/`annotationType`.
    pub annotation_impl_of: Option<TypeName>,
    /// `true` for a `sealed class`/`sealed interface`.
    pub is_sealed: bool,
    /// Direct subclasses known from the whole source module.
    pub sealed_subclasses: TypeNameList,
    /// `true` for an `abstract class` (not `sealed`).
    pub is_abstract: bool,
    /// `true` when this classifier leaves inherited abstract members unimplemented.
    pub has_unimplemented_abstract_members: bool,
    /// `true` for a source `open`/`sealed` class. Needed by backends because a subclass may be emitted
    /// from a different `IrFile`, so same-file subclass scans are not enough to decide JVM finality.
    pub is_open: bool,
    /// Semantic superclass internal name (`kotlin/Any` normally, or a user base class for
    /// `class B : A(args)`). Target-specific representation classes such as JVM enum bases are chosen by
    /// the backend.
    pub superclass: TypeName,
    /// Arguments to the base-class constructor (`: A(args)`) — lowered IR value ids, evaluated with
    /// `this`=value 0 and the primary-constructor params as values `1..=ctor_param_count`. Empty
    /// unless `superclass` is a user base class.
    pub super_arg_prelude: Vec<ExprId>,
    pub super_args: Vec<ExprId>,
    /// Checker-selected semantic parameter types parallel to `super_args`. A backend couples these to
    /// its physical superclass-constructor ABI without resolving the constructor again.
    pub super_ctor_params: Vec<Ty>,
    /// The checker-selected superclass constructor. Backends consume its declaration facts instead
    /// of comparing erased descriptors with the primary shape.
    pub super_ctor: IrConstructorTarget,
    /// Whether this is an `enum class`, including one that declares no entries.
    pub is_enum: bool,
    /// Enum entries in declaration order. Non-empty only for an `enum class`; the backend emits a static
    /// field per entry, a `$VALUES` array, a `<clinit>` that constructs them, and `values()`/
    /// `valueOf(String)`. Each [`IrEnumEntry`] carries its name, lowered constructor args, and optional
    /// synthesized-subclass fq name.
    pub enum_entries: Vec<IrEnumEntry>,
    /// Marks this class as the subclass an enum constant with a body is an instance of. It extends
    /// the enum (`superclass`), declares no constructor parameters of its own, and its primary
    /// constructor's superclass call (`super_args`) carries the constant's arguments.
    pub is_enum_entry: bool,
    /// `Some(..)` marks this class as a synthesized property-reference singleton: a `final class
    /// extends kotlin/jvm/internal/PropertyReference1Impl` (the `superclass`) with a `public static
    /// final INSTANCE`, a constructor `super(owner.class, name, signature, 0)`, and a `get(Object)
    /// Object` override that reads the referenced property via its getter.
    pub prop_ref: Option<PropRef>,
    /// When `Some`, this class is a synthesized function-reference subclass (`<Owner>$ref$N extends
    /// kotlin/jvm/internal/FunctionReferenceImpl implements Function<arity>`), emitted by
    /// `emit_func_ref_class`. Gives callable references real Kotlin reference EQUALITY (the base class
    /// compares owner/name/signature/boundReceiver) — `::f == ::f`, `a::m != b::m`.
    pub func_ref: Option<FuncRef>,
    /// Set when this class is a lambda realized as a class of its own (a target that cannot build
    /// the lambda at run time); see [`IrLambdaClass`].
    pub lambda: Option<IrLambdaClass>,
    /// Set when this class wraps function values converted to a fun interface; see
    /// [`IrSamWrapperClass`].
    pub sam_wrapper: Option<IrSamWrapperClass>,
    /// JVM declaration adapters. Most are synthetic bridges for generic/covariant overrides; a boxed
    /// value class also needs ordinary instance entries for interface methods whose implementation is
    /// realized as a static carrier function.
    pub bridges: Vec<Bridge>,
    /// Implemented interface internal names (`class C : I, J`). The class file lists them as
    /// `implements`; an interface declaration lists its super-interfaces here.
    pub interfaces: TypeNameList,
    /// `object Foo` — a singleton: a `public static final Foo INSTANCE` field, a private no-arg
    /// constructor, and a `<clinit>` that constructs the instance.
    pub is_object: bool,
    /// `true` for a synthesized `C$Companion` class: a private no-arg constructor and no own singleton
    /// field (the `Companion` instance is held by the outer class).
    pub is_companion: bool,
    /// `Some(companion_fq)` on a class with a `companion object`: emit a `public static final
    /// <companion> Companion` field, initialized in this class's `<clinit>`.
    pub companion_class: Option<TypeName>,
    /// What initializing this class initializes, and when ([`IrClassActivation`]).
    pub activation: IrClassActivation,
    /// Kotlin names of compiler-generated classifiers this class publishes as direct nested
    /// declarations, in declaration order. Source-declared nested classifiers are represented by
    /// their own [`IrClass`] ownership; this list is only for generated declarations whose producer
    /// explicitly owns the language-level publication contract (for example `$serializer`).
    pub published_nested_classifiers: Vec<String>,
    /// Secondary constructors — each an extra `<init>(params)` that delegates to the primary
    /// constructor (`constructor(…) : this(args)`) then runs its body. Empty for most classes.
    pub secondary_ctors: Vec<IrSecondaryCtor>,
    /// `false` for a class with NO primary constructor: the backend emits no primary `<init>`; every
    /// `<init>` comes from `secondary_ctors` (a `Super`-delegating one carries the init body). `true`
    /// for every other class (including synthesized/enum/object).
    pub has_primary_ctor: bool,
    /// Resolved annotations applied to this class (`@Anno(...) class TTT`) with their semantic
    /// retention. A backend decides how each retained annotation is represented; SOURCE-retained
    /// annotations are absent. Empty for a class with none.
    pub applied_annotations: DeclarationAnnotations,
    /// User annotations applied to this class's fields (property backing fields and enum-constant
    /// fields), by field name — emitted into each field's `Runtime[In]VisibleAnnotations`. Empty for a
    /// class whose fields carry none.
    pub field_annotations: Vec<FieldAnnotations>,
    /// User annotations that landed on the PROPERTY itself (`@Anno val v`, where the annotation's
    /// `@Target` admits `PROPERTY`), by stable property source order. Kotlin properties have no class-file
    /// declaration, so these are emitted onto a synthetic `get<Name>$annotations()` marker method
    /// that the property's `JvmPropertySignature` names. Empty for a class whose properties carry
    /// none. The marker pass consumes every entry that retains an annotation; an entry left after
    /// it records only erased optional expectations, which reach `@Metadata` as a flag alone.
    pub property_annotations: Vec<PropertyAnnotations>,
    /// User annotations declared on the PRIMARY constructor (`class C @Mark constructor(…)`) — the
    /// primary-`<init>` analogue of [`IrSecondaryCtor::annotations`], carrying retention per
    /// application like every other declaration's. Empty for a class with no primary constructor, or
    /// one that carries none.
    pub primary_ctor_annotations: DeclarationAnnotations,
    /// For an `annotation class`: its declared Kotlin retention. `None` for every other class. Drives the
    /// meta-annotations the emitter stamps on the annotation interface — kotlinc writes
    /// `@kotlin.annotation.Retention(<declared>)` for an EXPLICIT `@Retention(…)` plus
    /// `@java.lang.annotation.Retention(RUNTIME|CLASS|SOURCE)` always (RUNTIME when defaulted) — so
    /// consumers can read the retention back from the compiled class.
    pub annotation_retention: Option<AnnoRetention>,
}

/// How a function-reference subclass's `invoke` dispatches to its target.
#[derive(Clone, Debug)]
pub enum FrDispatch {
    /// Top-level / static target: `invokestatic call_owner.call_name(call_desc)`. All invoke params are
    /// the call arguments.
    Static,
    /// Unbound member `Type::m`: the FIRST invoke param is the receiver; `invokevirtual` on it.
    VirtualUnbound,
    /// Bound member `obj::m`: the receiver is captured (`this.receiver`); `invokevirtual` on it. All
    /// invoke params are the call arguments.
    VirtualBound,
    /// Bound extension `obj::ext`: the receiver is captured (`this.receiver`) and passed as the FIRST
    /// argument of `invokestatic call_owner.call_name(receiver, args…)`. `target_param_tys` leads with
    /// the receiver type; `param_tys` (the invoke args) map to `target_param_tys[1..]`.
    StaticBound,
}

impl IrClass {
    pub fn fq_name_id(&self) -> TypeName {
        self.fq_name
    }

    /// A sealed classifier's direct subclasses in kotlinc's order: lexicographical by Kotlin FQ name.
    pub fn sorted_sealed_subclasses(&self) -> Vec<TypeName> {
        let mut subclasses: Vec<TypeName> = self.sealed_subclasses.iter_ids().collect();
        subclasses.sort_by(|a, b| a.fq_name_cmp(*b));
        subclasses
    }

    /// Whether the property named `name` carries `@JvmField`. Production common lowering retains the
    /// resolved annotation identity on [`IrProperty`]; the richer field-annotation record remains the
    /// legacy metadata path's equivalent source of the same semantic fact.
    pub fn property_has_jvm_field(&self, name: &str) -> bool {
        self.properties.iter().any(|property| {
            property.name == name
                && property
                    .annotations
                    .iter()
                    .any(|annotation| annotation.matches("kotlin/jvm/JvmField"))
        }) || self.field_annotations.iter().any(|fa| {
            fa.field == name
                && fa
                    .annotations
                    .applications()
                    .any(|a| a.internal.matches("kotlin/jvm/JvmField"))
        })
    }

    pub fn fq_name(&self) -> String {
        self.fq_name.render()
    }

    pub fn fq_name_matches(&self, internal: &str) -> bool {
        self.fq_name.matches(internal)
    }

    pub fn superclass(&self) -> String {
        self.superclass.render()
    }

    pub fn superclass_matches(&self, internal: &str) -> bool {
        self.superclass.matches(internal)
    }

    pub fn has_non_top_superclass(&self) -> bool {
        self.superclass != crate::types::TypeName::ROOT
            && self.superclass != crate::types::wk::any()
    }

    pub fn annotation_impl_of(&self) -> Option<String> {
        self.annotation_impl_of.map(TypeName::render)
    }

    pub fn companion_class(&self) -> Option<String> {
        self.companion_class.map(TypeName::render)
    }

    pub fn companion_class_matches(&self, internal: &str) -> bool {
        self.companion_class
            .is_some_and(|name| name.matches(internal))
    }

    pub fn is_singleton(&self) -> bool {
        self.is_object || self.is_companion
    }
}

/// A JVM call bound to one synthesized property accessor.
#[derive(Clone, Copy, Debug)]
pub struct SynthesizedAccessorCall {
    pub class: u32,
    pub property: u32,
}

/// Which JVM class a value-class type operation names.
///
/// An unsigned array's box (`kotlin/UIntArray`) and its carrier (`int[]`) share one descriptor.
/// Realization records which of the two this exact type operation names; emission reads the record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrValueClassTypeRole {
    /// The value class itself (`kotlin/UIntArray`).
    Box,
    /// The declared carrier (`[I`).
    Carrier,
}

/// Box owner, carrier, and the role of one type operation. The two classfile names can collide
/// as descriptors, so the role is part of the record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrValueClassTypeOperation {
    pub boxed_owner: TypeName,
    pub carrier: Ty,
    pub role: IrValueClassTypeRole,
}

/// Where an inline callee's body places one of the lambdas a call passes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineLambdaPlacement {
    /// The body never uses it: no frame runs the lambda's body.
    Unused,
    /// The body invokes it, so the lambda's body runs in the caller's frame.
    Invoked,
    /// The body hands it to an object it constructs, whose method runs the lambda's body.
    Retained,
    /// The body does both: the lambda's body runs in the caller's frame at each invoke and again
    /// in the method of the object, each as its own copy, as kotlinc's inliner splices it.
    InvokedAndRetained,
}

impl InlineLambdaPlacement {
    /// The lambda's body runs in the caller's frame.
    pub fn runs_in_frame(self) -> bool {
        matches!(self, Self::Invoked | Self::InvokedAndRetained)
    }

    /// The lambda's body runs in the method of an object the callee constructs.
    pub fn runs_in_object(self) -> bool {
        matches!(self, Self::Retained | Self::InvokedAndRetained)
    }
}

/// The operand a plugin substitutes for its markers under one reified type parameter of an inlined
/// compiled body; see [`IrFile::reified_plugin_markers`].
#[derive(Clone, Debug)]
pub struct IrReifiedPluginMarker {
    /// Position of the reified type parameter among the callee's declared type parameters.
    pub type_parameter: usize,
    /// The type argument the call binds it to, which `operand` is planned for.
    pub argument: Ty,
    /// The callee's name for it, as its body's markers carry it.
    pub parameter: String,
    pub stubs: &'static [crate::plugins::PluginMarkerStub],
    pub operand: ExprId,
}

/// One lowered source file (`IrFile`) — its arenas. Index-based, bulk-freeable.
#[derive(Default)]
pub struct IrFile {
    pub package: Option<String>,
    /// Source location of the package keyword, if the file has a package directive.
    pub package_keyword_span: Option<crate::diag::Span>,
    pub source_line_count: u32,
    /// Every source file in this compilation, so a copied inline body can name the file it came
    /// from. Empty when a test builds an [`IrFile`] without the production compiler.
    pub source_debug: SourceDebug,
    /// Finalized source-language decision for recursive non-reified `typeOf` bounds. The JVM
    /// realizes this checked per-file fact; it does not select the policy itself.
    pub recursive_type_of: bool,
    /// `+WrapContinuationForTailCallFunctions`: a suspend function whose every suspension point is
    /// a tail call hands each callee its completion wrapped with the function's frame. The JVM
    /// realizes this per-file language decision; it does not select it itself.
    pub wraps_tail_call_continuations: bool,
    /// The file compiles under `CompanionBlocks`. Kotlin/Native then initializes a class as the
    /// JVM does, in the language rule's order; without it kotlinc-native initializes each class
    /// alone ([`crate::kotlin_version::Quirk::NativeClassInitializesAlone`]).
    pub companion_blocks_enabled: bool,
    /// What this file's compilation reproduces of kotlinc. Backends read their quirks from here,
    /// never from a process setting.
    pub reference: crate::kotlin_version::ReferenceProfile,
    /// The compilation's source language level, used when writing its metadata.
    pub source_language: crate::language_version::LanguageVersion,
    /// Whether common lowering leaves the text of a `Float` or `Double` constant to the run time
    /// instead of folding it outside a `const val` initializer, as kotlinc-wasm does while the
    /// profile has [`crate::kotlin_version::Quirk::WasmFloatingPointTextIsNotConstantFolded`].
    /// [`IrFile::record_body_constant_folding`] decides it before any body is lowered; a file built
    /// without the compiler folds it as the JVM does.
    pub floating_point_text_at_run_time: bool,
    /// Whether ordinary bodies read a string constant's `length` at run time.
    pub(crate) string_length_at_run_time: bool,
    /// Where a call on a `null` receiver checks nothing, as kotlinc-native and kotlinc-wasm do
    /// ([`crate::kotlin_version::Quirk::NullReceiverIsNotChecked`]), instead of throwing the JVM's
    /// `NullPointerException`. [`IrFile::record_klib_checks`] decides it for the file's
    /// compilation; the KLIB backends realize it and never ask the profile.
    pub null_receiver_is_unchecked: IrKlibChecks<bool>,
    /// Where `==` asks a non-nullable left operand for its `equals` without testing it, as
    /// kotlinc-native does ([`crate::kotlin_version::Quirk::NativeEqualityReceiverIsNotChecked`]),
    /// instead of comparing `null` safely as the JVM does. Recorded with
    /// [`Self::null_receiver_is_unchecked`].
    pub equality_receiver_is_unchecked: IrKlibChecks<bool>,
    /// Where the KLIB kotlinc fails compiling a call of a function whose type parameter has a
    /// primitive class bound after an interface bound
    /// ([`crate::kotlin_version::Quirk::PrimitiveBoundAfterInterfaceBoundCrashes`]); the backends
    /// reproduce that failure.
    pub primitive_bound_crashes: IrKlibChecks<bool>,
    /// Checked file-level annotation applications. These are declaration metadata, not syntax;
    /// backend plugins consume their folded values without retaining or reopening the source AST.
    pub file_annotations: DeclarationAnnotations,
    /// Guards the active-unit metadata handoff when a source is checked in several body groups.
    pub(crate) file_annotations_attached: bool,
    pub functions: Vec<IrFunction>,
    /// Per-parameter runtime types checked at the erased entry to a function-value adapter.
    pub(crate) function_bridge_parameters: crate::fx_hash::HashMap<FunId, Box<[Option<Ty>]>>,
    /// Target-neutral selected-call templates for local delegated properties. These are semantic
    /// plans, not function declarations: a backend may realize them without repeating resolution.
    pub local_delegate_plans: Vec<IrLocalDelegatePlan>,
    /// Stable declaration identity to the file-wide plan arena. Nested callables access the
    /// declaring property's plan without copying it or manufacturing another helper.
    pub(crate) local_delegate_plan_ids:
        crate::fx_hash::HashMap<crate::fir::LocalDelegatedPropertyId, u32>,
    /// JVM `$suspendImpl` body carriers (an interface member's, or an overridable class member's),
    /// keyed by carrier function id, with the exact owner and source-declaration function id. The JVM signature/default-stub boundaries consume
    /// these identities; they must not recover either one from the generated `$suspendImpl`
    /// spelling.
    pub jvm_suspend_impl_bodies: crate::fx_hash::HashMap<FunId, (TypeName, FunId)>,
    /// JVM continuation classes, keyed by class id, with the suspend function each one re-enters.
    /// The class's access and ABI scope are that function's facts.
    pub jvm_continuation_functions: crate::fx_hash::HashMap<ClassId, FunId>,
    /// Exact generated function metadata/debug contracts, keyed by semantic owning classifier.
    /// Producers publish once; backends consume function identities without name/descriptor scans.
    generated_member_publications: crate::fx_hash::HashMap<TypeName, IrGeneratedMemberPublication>,
    /// Debug-only contracts of generated top-level functions, which the file facade owns. They
    /// have no Kotlin `Function` record.
    generated_facade_functions: Vec<IrGeneratedFunctionPublication>,
    /// Exact common-IR functions bound to compiler-synthesized data-class roles. The common
    /// producer records these before any backend rename; metadata and target realization consume
    /// the identities without scanning method spellings.
    synthesized_data_class_members:
        crate::fx_hash::HashMap<(TypeName, IrDataClassMemberRole), FunId>,
    /// Stable checked-FIR callable identity to its realization in this file's function arena.
    /// Common lowering publishes the edge once; checked-operation realization consumes it without
    /// name lookup or overload reconstruction.
    pub checked_callable_functions: crate::fx_hash::HashMap<crate::fir::CallableId, FunId>,
    /// Frontend-plugin declaration identity to its predeclared common-IR callable. Backend plugin
    /// realization fills this exact declaration instead of rediscovering a generated member by
    /// owner/name/descriptor or emitting a duplicate alongside it.
    pub plugin_declaration_functions:
        crate::fx_hash::HashMap<crate::libraries::PluginExpressionDeclaration, Vec<FunId>>,
    /// Referenced current-module callables copied from finalized declaration headers. The stable
    /// identity remains only as an exact edge; the backend consumes this semantic container record
    /// instead of reopening the frontend module index.
    pub referenced_module_callables:
        crate::fx_hash::HashMap<crate::fir::CallableId, IrModuleCallable>,
    /// Referenced current-module properties with their complete checked declaration shape.
    pub referenced_module_properties:
        crate::fx_hash::HashMap<crate::fir::PropertyId, IrModuleProperty>,
    /// Referenced current-module singleton classifiers. Backends choose their storage field from
    /// this semantic singleton/companion shape without querying frontend declarations.
    pub referenced_module_classifiers: crate::fx_hash::HashMap<TypeName, IrModuleClassifier>,
    /// Selected module constructors and their declaration records.
    pub module_constructions: IrModuleConstructions,
    /// Complete checked applied hierarchy for every source classifier realized in this file.
    /// Common lowering copies it from the stable FIR index; target passes may inspect target-specific
    /// representation rules but must not reconstruct semantic inheritance through frontend lookup.
    pub classifier_hierarchies: crate::fx_hash::HashMap<TypeName, Vec<IrAppliedClassifier>>,
    pub superclass_chains: crate::fx_hash::HashMap<TypeName, Vec<TypeName>>,
    /// The interface defaults each source classifier inherits without overriding, as override
    /// resolution selected them; a target backend realizes each record without selecting one.
    /// The function names of each source classifier that keep more than one member slot, as
    /// override resolution grouped them. A target whose realization can merge two slots checks
    /// these records; it never compares the declarations again.
    pub function_slot_families:
        crate::fx_hash::HashMap<TypeName, Vec<crate::fir::ResolvedFunctionSlotFamily>>,
    pub inherited_defaults:
        crate::fx_hash::HashMap<TypeName, Vec<crate::fir::ResolvedInheritedDefault>>,
    /// The frontend-selected custom serializer construction of each source classifier whose
    /// `@Serializable(with = …)` names a serializer class, keyed by that classifier.
    pub custom_serializer_constructions:
        crate::fx_hash::HashMap<TypeName, IrCustomSerializerConstruction>,
    /// Frontend-selected primary constructors for serializer classes named on checked type
    /// occurrences, keyed by serializer identity and the annotated type's semantic argument count.
    pub type_use_serializer_constructions:
        crate::fx_hash::HashMap<(TypeName, u32), IrCustomSerializerConstruction>,
    /// Exact semantic property-override edges copied from stable FIR. A target backend may erase
    /// these types and materialize representation bridges, but it must not search declarations.
    pub property_overrides: crate::fx_hash::HashMap<TypeName, Vec<IrPropertyOverride>>,
    pub function_overrides: crate::fx_hash::HashMap<TypeName, Vec<IrFunctionOverride>>,
    /// Stable checked-FIR classifier declaration to its common-IR class realization. Member bodies
    /// attach through this edge; neither the sink nor a backend searches by rendered class name.
    pub checked_classifier_classes: crate::fx_hash::HashMap<crate::fir::DeclarationId, ClassId>,
    /// Backend-neutral lexical naming context for source classifiers declared in executable code.
    /// A target consumes this exact class-id ownership graph and chooses physical spellings.
    pub local_class_name_provenance: crate::fx_hash::HashMap<ClassId, IrLocalClassNameProvenance>,
    /// The same naming context for each source callable-reference node and each lambda node, by
    /// expression id. A target that realizes one as a class of its own names that class
    /// from it.
    pub callable_reference_provenance: crate::fx_hash::HashMap<u32, IrLocalClassNameProvenance>,
    /// The executable scope each source callable-reference and lambda node is written in,
    /// by expression id. A target that realizes one as a class of its own records that class's
    /// enclosure.
    pub callable_reference_enclosures: crate::fx_hash::HashMap<u32, IrEnclosure>,
    /// Every lifting site the file's bodies declare (see [`crate::fir::FirLiftingSite`]), by
    /// sequence and source position: the step's source name, and whether it is lifted at all.
    pub lifting_sequences:
        crate::fx_hash::HashMap<IrLiftingSequence, std::collections::BTreeMap<u32, IrLiftingEntry>>,
    /// Earliest declaring-member order for each logical lifting sequence. Overloads with the same
    /// source name share one sequence (and therefore one `$lambda$N` counter), while this separate
    /// fact lets a target restore declaration order when it realizes a helper later.
    pub lifting_sequence_source_order: crate::fx_hash::HashMap<IrLiftingSequence, u32>,
    /// The sequence and lifting site of each function lowered from a lambda or local function.
    pub lifted_functions:
        crate::fx_hash::HashMap<FunId, (IrLiftingSequence, crate::fir::FirLiftingSite)>,
    /// kotlinc's lifted name of each function in [`Self::lifted_functions`] whose enclosing
    /// callables are all lifted, once a target has numbered the sequences.
    pub lifted_names: crate::fx_hash::HashMap<FunId, String>,
    /// The declaration span of each function lowered from a source local function.
    pub local_function_spans: crate::fx_hash::HashMap<FunId, crate::diag::Span>,
    /// The class name a target chose for each source callable reference and lambda, by
    /// expression id.
    pub callable_reference_names: crate::fx_hash::HashMap<u32, TypeName>,
    /// The class a JVM naming pass realized for each lambda's inline-depth marker, by
    /// implementation. Only that pass writes it, from [`IrLambdaOrigin::class_provenance`];
    /// common lowering never stores a target spelling here.
    pub lambda_class_names: crate::fx_hash::HashMap<FunId, TypeName>,
    /// The declaration path a target sorts each class it named from provenance by, keyed by that
    /// name: kotlinc's `fqNameWhenAvailable`.
    pub declaration_paths: crate::fx_hash::HashMap<TypeName, String>,
    /// Qualified Kotlin source name for each source-declared class, keyed by its exact IR identity.
    /// This is an external-name boundary fact for metadata/plugins (for example a serialization wire
    /// name), not classifier identity. Keeping it on `ClassId` avoids guessing lexical nesting from
    /// a JVM `$` spelling, where a backticked `$` is indistinguishable from a physical separator.
    class_source_qualified_names: crate::fx_hash::HashMap<ClassId, KtString>,
    /// Exact stable-FIR declaration order for every source-declared classifier. Class metadata
    /// consumes this semantic order directly; a backend must not reconstruct it from debug lines,
    /// arena layout, or classifier spelling.
    class_source_orders: crate::fx_hash::HashMap<ClassId, u32>,
    /// Exact source declaration span for each source classifier. This survives the bounded parser
    /// unit only for diagnostics classified after representation selection.
    class_diagnostic_spans:
        crate::fx_hash::HashMap<ClassId, class_declaration_facts::ClassDiagnosticSpans>,
    /// Stable `(classifier declaration, interface-delegation ordinal)` to its generated storage
    /// field. Common lowering predeclares this source-ordered layout once and both checked
    /// constructor initializers and forwarding-plan materialization consume the exact coordinate.
    pub checked_interface_delegation_fields:
        crate::fx_hash::HashMap<(crate::fir::DeclarationId, u32), u32>,
    /// Interface-delegation ordinals whose checked constructor-body initializer has been consumed.
    /// Final forwarding materialization uses this identity edge as a completeness invariant; it
    /// never searches the constructor IR for a matching field assignment.
    pub checked_interface_delegation_initializers:
        crate::fx_hash::HashSet<(crate::fir::DeclarationId, u32)>,
    /// `(classifier declaration, interface-delegation ordinal)` to the calls its forwarders make on
    /// the delegate value, published by the checked constructor body that evaluates it.
    pub checked_interface_delegate_calls: crate::fx_hash::HashMap<
        (crate::fir::DeclarationId, u32),
        Box<[crate::fir::ResolvedDelegateMemberCalls]>,
    >,
    /// Stable enum-entry declaration to its compiler-generated common-IR subclass. The entry keeps
    /// the enum classifier as its semantic receiver in FIR; this transient edge only owns where its
    /// declared methods/properties are physically attached in the active file.
    pub checked_enum_entry_classes: crate::fx_hash::HashMap<crate::fir::DeclarationId, ClassId>,
    /// Source constructors consumed from checked FIR, keyed by stable declaration identity. This is
    /// common-IR state, not retained frontend state; every operand belongs to this file's IR arena.
    pub checked_constructor_bodies:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, IrCheckedConstructorBody>,
    /// Stable property identity to its source-oriented common-IR declaration.
    pub checked_properties: crate::fx_hash::HashMap<crate::fir::PropertyId, IrCheckedProperty>,
    /// Stable property identity to the storage/accessor declarations materialized in this file.
    /// Ordinary reads and writes remain checked semantic operations until a target consumes this
    /// table and chooses its representation.
    pub local_property_layouts:
        crate::fx_hash::HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
    /// Expression identity → the source classifier whose body owns it. Package-level bodies are
    /// absent. This is a semantic containment edge recorded while consuming FIR; target backends
    /// use it for representation decisions that depend on crossing a class-file boundary without
    /// reconstructing ownership from generated function or class names.
    pub expression_owners: crate::fx_hash::HashMap<ExprId, TypeName>,
    /// Class initialization blocks in source order. Member-property initializers remain attached to
    /// their declarations so a backend can merge both without consulting syntax.
    pub checked_class_initializers: Vec<IrCheckedClassInitializer>,
    /// For a class without a primary constructor, the values its initializers' locals are numbered
    /// above once they are composed into its secondary constructors: `this` is value 0, the
    /// constructor prefix and every constructor's parameters lie at or below this bound. A property
    /// initializer re-evaluated elsewhere (a generated member applying the default) reads its locals
    /// from here.
    pub secondary_initializer_value_bases: crate::fx_hash::HashMap<ClassId, u32>,
    pub checked_enum_entry_bodies:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, IrCheckedEnumEntryBody>,
    /// Lifted function parameter that carries a mutable capture's shared holder, keyed by
    /// `(function, parameter)`. `Ty` is the logical captured element type; each backend chooses its
    /// holder representation. Keeping this sparse semantic edge separate prevents JVM `Ref` classes
    /// from leaking into checked FIR or common function signatures.
    pub shared_capture_parameters: crate::fx_hash::HashMap<(FunId, u32), Ty>,
    /// A local or anonymous class field that carries a mutable capture's shared holder, keyed by
    /// `(class, field)`. `Ty` is the logical captured element type, which the field and its
    /// constructor argument keep in common IR. Backends realize the holder from this coordinate,
    /// never from a field name, constructor position, or expression shape.
    pub shared_class_capture_fields: crate::fx_hash::HashMap<(ClassId, u32), Ty>,
    /// A superclass-constructor parameter that forwards a mutable capture's shared holder, keyed by
    /// `(subclass, selected-super-parameter)`. `Ty` is the logical captured element type. The edge
    /// is independent of the argument and of the selected constructor's parameter type, so a
    /// backend realizes its holder ABI without reselecting a constructor or reading a descriptor.
    pub shared_super_capture_parameters: crate::fx_hash::HashMap<(ClassId, u32), Ty>,
    /// The same holder edge for a secondary `super(…)` that lowering prefixed with superclass
    /// captures. Keyed by `(subclass, secondary index, selected-super-parameter)`.
    pub shared_secondary_super_capture_parameters: crate::fx_hash::HashMap<(ClassId, u32, u32), Ty>,
    /// Exact closure identity of each local/anonymous-class capture by constructor-prefix identity.
    /// Transitive superclass forwarding consumes this coordinate instead of synthetic field names.
    pub class_capture_identities:
        crate::fx_hash::HashMap<(ClassId, u32), crate::fir::ClassCaptureIdentity>,
    /// A local class's capture order by first use (`order[position]` is a field), JVM-applied.
    pub class_capture_order: crate::fx_hash::HashMap<ClassId, Box<[u32]>>,
    /// Anonymous-object super-constructor arguments evaluated at the construction site.
    /// Keyed by `(anonymous classifier, super-parameter slot before an outer-instance prefix)`.
    /// The value is `(anonymous constructor parameter, source type-operator shells that stay in
    /// the anonymous constructor around the forwarded value)`.
    pub(crate) anonymous_super_forwards:
        crate::fx_hash::HashMap<(crate::fir::DeclarationId, u32), (u32, u8)>,
    /// Body-local static functions physically owned by a class, by exact function and owner
    /// identity. Their `$default` ABI uses the ordinary function marker rather than
    /// constructor/value-class markers; a target also uses the owner to re-enter a suspend local
    /// without scanning classes or recovering ownership from its generated name.
    pub class_static_local_functions: crate::fx_hash::HashMap<FunId, TypeName>,
    /// A multifile part's private functions, which the JVM names `<name>$<Part>`, by the name
    /// they had before: a synthetic accessor of one is still named from it (`access$<name>`).
    pub multifile_private_names: crate::fx_hash::HashMap<FunId, String>,
    pub classes: Vec<IrClass>,
    /// Exact generated-class identities keyed by their semantic role within a source owner.
    generated_classes: crate::fx_hash::HashMap<(TypeName, IrGeneratedClassRole), ClassId>,
    /// Exact generated-function identities keyed by their semantic role within a class.
    generated_functions: crate::fx_hash::HashMap<(TypeName, IrGeneratedFunctionRole), FunId>,
    /// Exact generated-constructor identities keyed by their semantic role within a class.
    generated_secondary_constructors:
        crate::fx_hash::HashMap<(TypeName, IrSecondaryConstructorRole), u32>,
    /// Exact `New` expressions targeting a generated secondary constructor. This call-site edge
    /// preserves the selected declaration through target representation passes.
    generated_secondary_constructor_calls:
        crate::fx_hash::HashMap<ExprId, (ClassId, IrSecondaryConstructorRole, u32)>,
    /// Source type aliases declared directly in a classifier, keyed by that classifier's semantic
    /// identity. These are pending-free declaration headers copied by common lowering; they carry
    /// no body, parser identity, source range, or backend representation.
    pub class_type_aliases: crate::fx_hash::HashMap<TypeName, Vec<IrTypeAlias>>,
    /// Source functions declared directly in this file's package. These are complete semantic
    /// declaration records copied from finalized Pass-1 headers. A backend may combine them with
    /// the post-pass physical function realization, but must not reopen the frontend index.
    pub package_functions: Vec<IrPackageFunction>,
    /// The Kotlin `main` this file declares, if any. See [`IrEntryPoint`].
    pub entry_point: Option<IrEntryPoint>,
    /// The `fun box(): String` test entry this file declares, as the frontend selected it
    /// (`fir::ResolvedModuleIndex::source_box_entry`). A runnable backend starts a `codegen/box`
    /// program here and never looks for `box` by its spelling.
    pub box_entry: Option<FunId>,
    /// Source properties declared directly in this file's package. Storage/accessor representation
    /// remains target-owned; this record contains only checked Kotlin declaration semantics.
    pub package_properties: Vec<IrPackageProperty>,
    /// Source type aliases declared directly in this file's package. Like classifier aliases, these
    /// carry a pending-free expansion and metadata spelling without retaining syntax coordinates.
    pub package_type_aliases: Vec<IrTypeAlias>,
    /// JVM value-class identity to secondary-constructor declarations consumed into static
    /// `constructor-impl` methods. Populated only by the JVM representation pass.
    pub jvm_value_class_secondary_ctors:
        crate::fx_hash::HashMap<TypeName, Vec<IrJvmValueClassSecondaryCtor>>,
    /// Top-level properties — static fields on the facade, initialized in `<clinit>` in order.
    pub statics: Vec<IrStatic>,
    /// Static indices whose storage was moved from a companion declaration to its outer class by the
    /// JVM companion-storage pass. Common lowering never populates this physical realization table.
    jvm_companion_hoisted_statics: crate::fx_hash::HashSet<u32>,
    /// A class companion's initializer body (property stores that stayed in source order, then
    /// `init` blocks), run by the outer class `<clinit>` after the companion instance is stored.
    /// The companion constructor does not run it. Interface and enum companions are absent: their
    /// initializers stay on the companion's own storage path.
    companion_clinit_bodies: crate::fx_hash::HashMap<TypeName, ExprId>,
    /// JVM field name of a static whose source name its owner already uses for another static
    /// field (a hoisted companion property beside a same-named `companion { … }` property).
    jvm_static_field_names: crate::fx_hash::HashMap<u32, String>,
    /// Statics realized as `@JvmField` public fields (no accessors, no bridges) by JVM property
    /// storage passes. Common lowering never populates this physical realization table.
    jvm_field_statics: crate::fx_hash::HashSet<u32>,
    /// Delegated properties the JVM realized without delegate storage (a singleton or constant
    /// delegate) and their `get<X>$delegate` methods. Common lowering never populates it.
    jvm_in_place_delegates: jvm_delegate_realization::JvmInPlaceDelegates,
    /// Exact companion property declaration → its JVM outer-class static realization. The property
    /// index is stable within its declaring class; backend consumers must not recover this edge by
    /// matching the property's spelling against a static field name.
    jvm_companion_property_statics: crate::fx_hash::HashMap<(TypeName, u32), u32>,
    /// Exact delegated companion property declaration → the outer-class static holding its
    /// `x$delegate`. Kept apart from `jvm_companion_property_statics`: the delegate is storage the
    /// property's accessors read, not the property itself.
    jvm_companion_delegate_statics: crate::fx_hash::HashMap<(TypeName, u32), u32>,
    /// Exact class property declaration → the JVM names realized for its default accessors.
    /// Populated only by JVM realization passes; see [`jvm_accessor_names`].
    jvm_property_accessor_names:
        crate::fx_hash::HashMap<(TypeName, u32), jvm_accessor_names::JvmAccessorNames>,
    /// Static index → the JVM names realized for its default accessors. JVM-populated only.
    jvm_static_accessor_names: crate::fx_hash::HashMap<u32, jvm_accessor_names::JvmAccessorNames>,
    /// User annotations applied to FUNCTIONS (top-level and members share the `functions` arena),
    /// by function id, retaining the resolved semantic retention. A side table rather than a field on [`IrFunction`], for the
    /// same reason [`IrClass::field_annotations`] is one: the overwhelming majority of functions
    /// carry none, and every synthesized function stays constructible without naming them.
    pub function_annotations: crate::fx_hash::HashMap<u32, DeclarationAnnotations>,
    /// The classifiers of the SOURCE-retained annotations a source function applies, by function
    /// id. Nothing emits them; they are checked facts a compiler plugin reads (Compose's
    /// `@NonSkippableComposable`).
    pub function_source_annotations: crate::fx_hash::HashMap<u32, Vec<TypeName>>,
    /// What the Compose plugin recorded from this file's source at the handoff, for its body
    /// transform. `None` unless the plugin is active and the file declares a composable function.
    pub compose: Option<Box<crate::plugins::compose::ComposeFileFacts>>,
    /// What compiler plugins recorded from this file's source at the handoff, for their own later
    /// phases. The atomicfu plugin records its facts here when the file declares an atomic it
    /// lowers.
    pub plugin_facts: PluginFileFacts,
    /// The Parcelize plugin's handoff facts; `None` unless the file declares a parcelized class.
    pub parcelize: Option<Box<crate::plugins::parcelize::ParcelizeFileFacts>>,
    /// Package functions a compiler plugin gave physical parameters their declaration does not
    /// have (Compose's `$composer` and `$changed`). Metadata records their realized signature.
    pub plugin_extended_signatures: crate::fx_hash::HashSet<FunId>,
    /// `(class, property source order)` → the synthetic `get<Name>$annotations()` marker method that carries
    /// that property's annotations. The property's `JvmPropertySignature` names the marker, so
    /// emission reads its FINAL name from here (the value-class pass may have mangled it).
    pub property_annotation_markers: crate::fx_hash::HashMap<(TypeName, u32), u32>,
    /// Package property declaration → the JVM facade's synthetic annotation marker. Populated only
    /// by JVM realization; common lowering carries only the property's semantic annotation facts.
    jvm_package_property_annotation_markers: crate::fx_hash::HashMap<crate::fir::PropertyId, u32>,
    /// The JVM facade's synthetic annotation marker of each annotated package typealias, by the
    /// alias's source order. Populated only by JVM realization.
    jvm_type_alias_annotation_markers: crate::fx_hash::HashMap<u32, u32>,
    pub exprs: Vec<IrExpr>,
    /// Checked source/synthetic origin for every expression produced by FIR lowering. Legacy IR may
    /// leave this sparse during migration; the consuming FIR path records every generated node.
    pub fir_origins: crate::fx_hash::HashMap<ExprId, IrNodeOrigin>,
    /// Checked lexical target depth for source returns lowered from FIR. The return node remains an
    /// ordinary backend-neutral `IrExpr::Return`; inline expansion consumes/decrements this fact as
    /// lambda bodies cross lexical boundaries, so no source label or AST identity survives.
    pub checked_return_depths: crate::fx_hash::HashMap<ExprId, u32>,
    /// Each inline-return frame's label, keyed by the fact that owns it. A frame that stores a
    /// result is keyed by that result's declaration. A `Unit` frame has no declaration and is keyed
    /// by its loop. An inline expansion's returns leave through `break` to that label after storing
    /// their value. A return in the expansion's own body stores it by the declaration's value
    /// index; one in a lambda body nested in it writes [`IrExpr::SetFrameResult`], which every
    /// renumbering of either body leaves pointing at the same frame.
    pub inline_return_frames: crate::fx_hash::HashMap<ExprId, String>,
    /// `try` expressions whose result is the value of a spliced inline lambda protected by the
    /// inline call's cleanup. This is semantic inline-frame provenance: a backend chooses how the
    /// result crosses `finally`; common IR does not prescribe a local slot, reload, or branch.
    pub inline_cleanup_results: crate::fx_hash::HashSet<ExprId>,
    /// Sparse construction facts keyed by the ordinary [`IrExpr::New`] identity. Common lowering
    /// keeps one generic construction node; a backend consumes this semantic annotation tag when it
    /// must realize annotation instances through a platform-specific implementation class.
    pub annotation_constructions: crate::fx_hash::HashMap<ExprId, IrAnnotationConstruction>,
    /// The annotation implementation classes created for a construction in a non-private inline
    /// function's body, which kotlinc marks part of the public ABI (`isInPublicInlineScope`): a
    /// caller in another module regenerates them.
    pub public_abi_annotation_implementations: crate::fx_hash::HashSet<TypeName>,
    /// Each annotation class this file declares → the closed declaration default of each element
    /// that has one, by element name. A backend records them with the annotation's declaration.
    pub annotation_element_defaults: crate::fx_hash::HashMap<TypeName, Vec<(String, AnnoValue)>>,
    /// Current class identity → semantic superclass-constructor parameter ordinals omitted by its
    /// primary delegation. Kept separate from `super_args` so common IR does not encode a target's
    /// mask/marker ABI.
    pub super_constructor_default_arguments: crate::fx_hash::HashMap<TypeName, Vec<u32>>,
    /// Current class → exact dependency constructor selected for its primary `super(…)`
    /// delegation. The semantic operands/types remain on [`IrClass`]; the backend fills the opaque
    /// physical descriptor through this provider identity before emission.
    pub external_super_constructors: crate::fx_hash::HashMap<TypeName, IrExternalConstructorTarget>,
    /// `(current class, secondary-constructor ordinal)` → exact dependency constructor selected for
    /// that constructor's `super(…)` delegation. Kept beside, rather than inside, the constructor so
    /// non-JVM consumers need not carry a physical realization field on every declaration.
    pub external_secondary_super_constructors:
        crate::fx_hash::HashMap<(TypeName, u32), IrExternalConstructorTarget>,
    /// Exact `SetField` expression identities that realize a source property declaration's
    /// initializer. A later assignment can target the same field with the same value, so backend
    /// storage passes must consume this linkage instead of recognizing stores by shape or spelling.
    pub property_initializer_stores: crate::fx_hash::HashSet<ExprId>,
    /// The source position of every expression node; see `node_positions`.
    positions: node_positions::IrNodePositions,
    /// Lines generated expressions map to at one physical point; see `debug_lines`.
    generated_lines: debug_lines::GeneratedLineMarks,
    /// Source names for `IrExpr::Variable` nodes included in `LocalVariableTable`.
    /// Compiler-generated temporaries are omitted.
    pub value_names: crate::fx_hash::HashMap<u32, String>,
    /// Sparse inline origin for debug-visible local declarations. Source spelling remains in
    /// `value_names`; target-specific decoration is deliberately deferred to the backend.
    debug_local_provenance: crate::fx_hash::HashMap<ExprId, IrDebugLocalProvenance>,
    /// What same-module inline expansions copied and left unread; see `inline_copies`.
    inline_expansions: inline_copies::InlineExpansions,
    /// Lifted lambda implementation id → stable source origin and lexical binding context.
    pub lambda_origins: crate::fx_hash::HashMap<u32, IrLambdaOrigin>,
    /// Specialized function → the implementation it was copied from and the expansion that copied it.
    pub specialized_functions: crate::fx_hash::HashMap<FunId, IrSpecializedFunction>,
    /// Copied construction → its position in the expansion, shared with
    /// [`Self::specialized_anonymous_classes`] so one call numbers lambdas and anonymous objects
    /// together.
    pub specialized_expansion_order: crate::fx_hash::HashMap<FunId, u32>,
    /// Specialized anonymous class → the class it was copied from and the expansion that copied it.
    pub specialized_anonymous_classes:
        crate::fx_hash::HashMap<ClassId, IrSpecializedAnonymousClass>,
    /// Declaration classes of anonymous objects whose members use a reified inline parameter.
    /// Recorded when a call site copies the class. The JVM emits `needClassReification` for these
    /// classes from this set alone.
    pub reified_anonymous_declarations: crate::fx_hash::HashSet<ClassId>,
    /// Lambda implementations whose bodies execute a runtime reified operation. Every source
    /// implementation, including a nested one, and each specialized call-site copy are recorded
    /// semantically. A backend independently chooses the physical closure representation needed
    /// to realize that operation.
    pub runtime_reified_lambda_implementations: crate::fx_hash::HashSet<FunId>,
    /// A lambda declared in an inline function whose signature names an anonymous class. The
    /// declaration is a class, and each call copies it when that class is copied with the
    /// expansion. This is independent of a reified operation in the body.
    pub inline_anonymous_lambdas: crate::fx_hash::HashSet<FunId>,
    /// Class index of a function already published as that class's method.
    pub class_method_owners: crate::fx_hash::HashMap<FunId, Vec<u32>>,
    /// The checked types of every expression node; see `node_types`.
    types: node_types::IrNodeTypeColumn,
    /// Deferred source-local declaration → its declared semantic type before an inline expansion
    /// specializes type parameters. The parser supplies a target-neutral zero expression because
    /// the source omitted an initializer; a backend uses this provenance to choose that target's
    /// storage representation and physical zero without changing the specialized semantic type.
    pub deferred_local_types: crate::fx_hash::HashMap<ExprId, Ty>,
    /// What common lowering decided about each `when` (and `if`) a backend emits.
    pub whens: when_facts::IrWhenFacts,
    /// Source binding reads and the checked binding's reassignment contract. The expression key is
    /// always an [`IrExpr::GetValue`]; storage realization remains backend-owned.
    pub binding_read_stability: crate::fx_hash::HashMap<ExprId, IrBindingStability>,
    /// The null guard of every lowered safe call (`a?.f()`), and of an elvis over one
    /// (`a?.f() ?: b`), keyed by its `When`: the first branch tests the temporary against `null` and
    /// yields the null result (the elvis's right side), the `else` is the selector (the elvis's
    /// left value). Recorded where they are lowered, so a backend lays the guard out as its platform
    /// compiler does without recognizing the shape again.
    pub null_guards: crate::fx_hash::HashSet<ExprId>,
    /// The temporary `value as? T` evaluates its operand into, keyed by its `Variable`. Only the
    /// `is T` test and the matching branch's cast read it, so a backend may store the operand's
    /// physical value without first converting it to the operand's semantic type.
    pub safe_cast_temporaries: crate::fx_hash::HashSet<ExprId>,
    /// `::prop.isInitialized`, recorded when lowering `LateinitFieldRead`. The probe compares the
    /// property with null and does not throw. A backend chooses the raw field, getter, or bridge.
    pub lateinit_initialization_probes: crate::fx_hash::HashSet<ExprId>,
    /// Lowered `&&`/`||` identities and their source operators. Backends consume this provenance;
    /// the same generic `when` written by hand must remain distinguishable.
    pub short_circuits: crate::fx_hash::HashMap<ExprId, IrShortCircuitKind>,
    /// Local assignments a lowering generated without the increment or compound-assignment form a
    /// source update has (kotlinc's `index = index + 1` in `WithIndexLoopHeader`). A target emits
    /// them as the plain arithmetic and store they are, never as a fused increment.
    pub plain_updates: crate::fx_hash::HashSet<ExprId>,
    /// Local-storage blocks originating from postfix `++`/`--`:
    /// `val old = x; x = old.inc(); old`.
    pub postfix_updates: crate::fx_hash::HashSet<ExprId>,
    /// Boolean negations (kotlinc's `not`), spelled as `operand == false`; see `negations`.
    pub negations: crate::fx_hash::HashSet<ExprId>,
    /// Pre-test loops whose body block is a transparent scope, as the body of a `for` loop kotlinc's
    /// `ForLoopsLowering` rebuilt as a `while` is (an `IrComposite`): the declarations it opens with
    /// stay in scope until the loop ends.
    pub transparent_loop_bodies: crate::fx_hash::HashSet<ExprId>,
    /// Post-test loops a counted `for` loop was realized as that keep the `for` loop's origin, with
    /// a body opening with the loop variable's initialization (kotlinc's `FOR_LOOP_NEXT` block
    /// heading a `FOR_LOOP_INNER_WHILE` body: the guarded do-while that steps first). kotlinc's
    /// `visitDoWhileLoop` emits that initialization ahead of the loop's labels, so the body's locals
    /// keep their ranges through the condition. Any other post-test loop, a written one or the
    /// overflow-guarded counted shape (`doWhileCounterLoopOrigin`), ends a local the condition does
    /// not read at the condition (`endUnreferencedDoWhileLocals`).
    pub for_loop_next_loops: crate::fx_hash::HashSet<ExprId>,
    /// The casts the source wrote (`x as T`). Every other cast is compiler-inserted, kotlinc's
    /// `IMPLICIT_CAST` (an `as?`'s narrowing after its `is`, a carrier handed on as its function
    /// type): the value is already known to be a `T`, so a backend narrows it with a plain cast
    /// rather than the checked cast a written `as` needs.
    pub written_casts: crate::fx_hash::HashSet<ExprId>,
    /// The subset of [`Self::null_guards`] introduced by an elvis over a safe call. A backend may
    /// need this provenance when statement emission differs from a safe call's literal-null arm;
    /// it must not recover that distinction from the lowered branch shape.
    pub elvis_safe_call_guards: crate::fx_hash::HashSet<ExprId>,
    /// The subset of [`Self::null_guards`] the JVM value-class pass writes to box or unbox a
    /// nullable value class (`dup; ifnull; box-impl`). It is laid out like a safe call but is a
    /// conversion of one, so it never folds into a safe-call chain's shared null exit.
    pub jvm_value_class_null_guards: crate::fx_hash::HashSet<ExprId>,
    /// Values a JVM value-class underlying-property read leaves in an erased generic slot as an
    /// ordinary primitive wrapper (`R<Int>.value`: `Object` containing `Integer`). The JVM
    /// representation pass records the exact expression identity; emission must not infer this
    /// distinction from the scalar carrier, because unsigned and user value classes use their own
    /// boxes and an ordinary generic function result is unboxed before primitive equality.
    pub jvm_erased_primitive_wrapper_values: crate::fx_hash::HashSet<ExprId>,
    /// Value-class type operations whose box and carrier are different JVM classes.
    /// Realization writes the role; emission reads it and does not rediscover it.
    pub value_class_type_operations: crate::fx_hash::HashMap<ExprId, IrValueClassTypeOperation>,
    /// JVM value-class unbox call -> the exact type operation selected as its receiver. The
    /// adaptation boundary records this edge when it creates the call; later representation
    /// analysis consumes the identity and never recognizes an unbox operation by its spelling.
    pub value_class_unbox_type_operation_edges: crate::fx_hash::HashMap<ExprId, ExprId>,
    /// JVM null-safe value-class unbox call -> the type operation whose value it unboxes through
    /// its temporary (`a as X?`: `checkcast X`, then `unbox-impl` unless null). The call reads the
    /// temporary, so it is not the call's receiver, but it is the same checked box.
    pub value_class_null_safe_unbox_type_operation_edges: crate::fx_hash::HashMap<ExprId, ExprId>,
    /// Each declaration's default-argument entry, by the declaration's `FunId`, once a target's
    /// shared default-argument lowering has realized it as an ordinary function of this file.
    pub default_entries: crate::fx_hash::HashMap<FunId, FunId>,
    /// Each constructor another module or file may build through with arguments left out, by its
    /// class and ordinal (0 the primary, `n` the `n`th secondary): the constructor of the class
    /// that the shared default-argument lowering realized as that constructor's entry. A checked
    /// constructor and one a library exports under a KLIB identity share it. See
    /// [`crate::backend::construction_entries`].
    pub constructor_default_entries: crate::fx_hash::HashMap<(ClassId, u32), IrConstructorTarget>,
    /// Each entry another module constructs a class of this file, or reads its object, through,
    /// by the entry's `FunId`: the class it answers. See [`crate::backend::construction_entries`].
    pub(crate) construction_entries: crate::fx_hash::HashMap<FunId, ClassId>,
    /// Each exported overridable member's dispatching entry, by the member's `FunId`: the function
    /// another module's call reaches it through, which dispatches on the receiver.
    pub(crate) dispatch_entries: crate::fx_hash::HashMap<FunId, FunId>,
    /// Each function a library binds to the Native runtime: a bodyless one to the runtime symbol
    /// it calls, one with a body to the symbol the runtime calls it back through.
    pub runtime_bindings: crate::fx_hash::HashMap<FunId, RuntimeBinding>,
    /// Each enum class's initializer, which builds its constants and then its companion, once a
    /// target's shared enum lowering ([`crate::backend::enums`]) has realized it as an ordinary
    /// function of this file. A target whose companion getter runs first calls it before building
    /// the companion, so touching the companion builds the constants first.
    pub(crate) enum_initializers: crate::fx_hash::HashMap<ClassId, FunId>,
    /// Bodyless dependency functions the target imports from its host ([`IrHostImport`]).
    pub host_imports: crate::fx_hash::HashMap<FunId, IrHostImport>,
    /// JavaScript host implementations of checked source and dependency declarations.
    pub js_externals: crate::fx_hash::HashMap<FunId, IrJsExternal>,
    /// Compiler-generated functions that guard and run dependency files' top-level initialization.
    pub dependency_file_initializers: crate::fx_hash::HashSet<FunId>,
    /// The same, for a CLASS HEADER (supertypes, primary-constructor parameters, type-parameter
    /// bounds), keyed by the class's fully-qualified name.
    pub class_declared_spellings:
        crate::fx_hash::HashMap<crate::types::TypeName, crate::spelling::DeclaredSpellings>,
    /// Where a class's declared superclass stands in its source supertype list, keyed by the class's
    /// fully-qualified name. `@Metadata` lists supertypes in source order (`class C : I, Base(), J`
    /// writes `I, Base, J`), while [`IrClass::superclass`] keeps the superclass apart. A written
    /// superclass has an entry, `kotlin.Any` included; an implicit one has none.
    pub class_superclass_positions: crate::fx_hash::HashMap<crate::types::TypeName, u32>,
    /// The same, for a class PROPERTY, keyed by `(class fully-qualified name, stable declaration
    /// order)`. Source spelling is metadata payload, not declaration identity: an ordinary property
    /// and one or more member-extension properties may legally share a name.
    pub prop_declared_spellings:
        crate::fx_hash::HashMap<(crate::types::TypeName, u32), crate::spelling::DeclaredSpellings>,
    /// Function ids realizing an extension receiver among their physical parameters. Metadata and JVM
    /// default-argument masks consume this semantic fact directly; neither may infer receiver-ness
    /// from the synthetic `$receiver` parameter spelling. WHERE that receiver sits is the declared
    /// parameters' `context_count`: Kotlin signs a context extension `(contexts…, receiver,
    /// values…)`, so the receiver is `params[0]` only when the function declares no `context(…)`
    /// clause.
    pub extension_receiver_fns: crate::fx_hash::HashSet<u32>,
    /// Members this file's `companion { … }` blocks declared, placed on their classes.
    pub companion_blocks: IrCompanionBlocks,
    /// Each class's Kotlin declaration record, built from the checked IR at the backend handoff,
    /// before any target lowering rewrites a declaration. `None` for a class the record cannot
    /// describe.
    pub class_declarations: crate::fx_hash::HashMap<
        TypeName,
        Option<crate::metadata::class_declarations::ClassDeclarationRecord>,
    >,
    /// Member EXTENSION properties per class (`object Tools { val Int.doubled get() = … }`), keyed by
    /// the declaring class's fq name. Lowering realizes each as accessor METHODS (`getDoubled(I)I`),
    /// which erases property-ness from the IR — class `@Metadata` needs the declaration back: a
    /// `Property` record with `Property.receiver_type` (f5) and the accessor `JvmPropertySignature`,
    /// NOT a `Function` record for the accessor (kotlinc emits none), or a consumer cannot resolve
    /// `import Tools.doubled` / `5.doubled` from the classpath.
    pub member_ext_props: crate::fx_hash::HashMap<TypeName, Vec<MemberExtProp>>,
    type_reflection: TypeReflectionFacts,
    compiled_inline_calls: compiled_inline_calls::CompiledInlineCalls,
    /// Function ids declared `inline`. This is the declaration-semantic set used by metadata;
    /// visibility-specific inline handling remains in [`Self::public_inline_functions`].
    pub inline_fns: crate::fx_hash::HashSet<u32>,
    /// Checked inline-accessor functions and use-site splice records, owned with property IR.
    pub(crate) inline_property_access: properties::IrInlinePropertyAccess,
    /// Function ids with a value parameter (context parameters excluded) or extension receiver of a
    /// function type, as the checker classified the declaration.
    pub function_typed_parameter_fns: crate::fx_hash::HashSet<u32>,
    /// Call expressions whose stable current-module target is semantically `inline`. Target
    /// realization may replace the stable [`Callee::Module`] edge with a physical call, so this
    /// expression-owned fact preserves inline-lambda ownership without asking the backend to recover
    /// declaration semantics from a facade/name pair.
    pub module_inline_calls: crate::fx_hash::HashSet<ExprId>,
    /// Ordinary checked call sites whose selected declaration is semantically inline. Unlike a
    /// target callee handle, this fact survives provider realization and is available even when a
    /// public inline call legally remains as a non-inlined fallback.
    pub inline_call_sites: crate::fx_hash::HashSet<ExprId>,
    /// Callable-reference expressions consumed as inline arguments. This is the checked argument
    /// edge itself, recorded while argument mapping still owns the decision; backends must not
    /// rediscover consumption by scanning expression parents or adapter bodies.
    pub inline_callable_reference_arguments: crate::fx_hash::HashSet<ExprId>,
    /// Operand declarations which stage a bound callable-reference receiver before its inline
    /// adapter is spliced. The declaration remains the source-evaluation point; a target may omit
    /// its initializer only when every read is an authenticated receiver-erased dependency call
    /// whose exported effect proves the exact singleton access inert.
    pub(crate) inline_callable_reference_receiver_bindings: crate::fx_hash::HashSet<ExprId>,
    /// Adapter body root -> the exact value returned by that adapter. Callable-reference lowering
    /// records this while constructing the body, before wrapping it in `return`/`block`; consumers
    /// never inspect the generated body shape to recover the invocation template.
    pub(crate) callable_reference_adapter_results: crate::fx_hash::HashMap<ExprId, ExprId>,
    /// Complete evaluation regions for semantically inline calls, including any source-order
    /// operand prelude and any consumed inline-body template. This target-neutral fact survives
    /// provider realization and structural expansion, so backends need not reconstruct an inline
    /// call from the resulting block/loop shape.
    pub inline_regions: crate::fx_hash::HashSet<ExprId>,
    /// Blocks that are a callable's own scope: its body block, the source block the body lowers
    /// from, and any block lowering wraps between them. A value declared in one is in scope until
    /// the callable ends, as a Kotlin function's own locals are; a nested block's end with it.
    pub callable_scopes: crate::fx_hash::HashSet<ExprId>,
    /// Anonymous initializer (`init { … }`) bodies. kotlinc gives such a block's opening and
    /// closing lines entries of their own, even where no instruction of the block sits on them.
    pub initializer_blocks: crate::fx_hash::HashSet<ExprId>,
    /// Source operator, conversion, indexing and member calls realized as builtin operations, on
    /// the node that realizes each.
    pub builtin_calls: crate::fx_hash::HashMap<ExprId, IrBuiltinCall>,
    /// Blocks that realize a source safe call `receiver?.selector`: a receiver temporary and a
    /// null-guarded selector.
    pub safe_calls: crate::fx_hash::HashSet<ExprId>,
    /// Temporaries that hold an elvis's left value, by the line the elvis starts on.
    pub elvis_temporaries: crate::fx_hash::HashMap<ExprId, u32>,
    /// Compiler-generated `Variable` declarations whose semantic role is holding a call operand:
    /// an inline expansion's parameter (argument, receiver, or capture), or an argument preserved
    /// for evaluation order. This is provenance, not a storage decision; a backend decides how
    /// that role participates in its own frame or register allocation.
    pub call_operand_bindings: crate::fx_hash::HashSet<ExprId>,
    /// Call-operand declarations a call reordered by its named arguments introduces to evaluate
    /// them in source order (kotlinc's temporaries), rather than holders that stage an operand or
    /// bind an expanded callable's parameters or captures. A reused declaration leaves this subset
    /// when an inline expansion adopts it as its own formal binding. This records purpose; each
    /// backend still owns storage and lifetime decisions.
    pub argument_evaluation_bindings: crate::fx_hash::HashSet<ExprId>,
    /// The call-operand holders of one inline lambda invocation, consecutive in its block: the
    /// invocation evaluates every operand before it binds any. A backend chooses the binding order.
    pub invocation_operand_bindings: crate::fx_hash::HashSet<ExprId>,
    /// Unnamed `Variable` declarations holding a destructuring declaration's container. This is
    /// source-role provenance; a backend decides whether that role affects physical debug lines.
    pub destructuring_containers: crate::fx_hash::HashSet<ExprId>,
    /// Inline lambda-argument markers whose store takes the target's synthetic inline line rather
    /// than a source line. Common lowering flags the marker of an `@InlineOnly` expansion whose
    /// lambda body starts on the call's own line; a target maps it to its synthetic-line
    /// convention (the JVM records `fake.kt:1` in the class's source map).
    pub inline_synthetic_lines: crate::fx_hash::HashSet<ExprId>,
    /// Reads of a local narrowed by a smart cast, with or without a conversion over them.
    /// kotlinc's implicit-not-null lowering repositions its shared builder at every type operator
    /// it visits inside the checked value, so the check of such a value reads at the line of the
    /// last one (see the dropped-value lines in the JVM backend).
    pub smart_cast_reads: crate::fx_hash::HashSet<ExprId>,
    /// Expressions that realize a call of an external inline function from its declaration plan
    /// (the checked inline-body contract), as opposed to a same-module splice. kotlinc's inliner
    /// owns the debug surface around such an expansion: it spills a pending operand-stack value
    /// across it and resets the line in effect when it ends, so the enclosing call's line is
    /// marked again at the next instruction.
    pub external_inline_expansions: crate::fx_hash::HashSet<ExprId>,
    /// Expressions whose line mark is a line of an external inline declaration's own body: the
    /// frame's set-up statements (an iteration's loop prelude) and the close of a spliced lambda
    /// frame. A target maps the line through the class's source map under the expanding call
    /// rather than writing the raw number.
    pub external_frame_lines: crate::fx_hash::HashMap<ExprId, IrExternalFrameLine>,
    /// Blocks whose close ends an external inline declaration's frame: the frame's closing line
    /// is marked on a `nop` before the frame's locals close, so their ranges extend past it.
    pub external_frame_closes: crate::fx_hash::HashMap<ExprId, IrExternalFrameLine>,
    /// Function ids declared `operator` — `@Metadata` `Function.flags` bit 8, so a consumer admits
    /// the conventional call form (`recv(args)`, `a[i]`); the JVM method carries no such bit.
    pub operator_fns: crate::fx_hash::HashSet<u32>,
    /// Function ids declared `infix` (metadata bit 9, `a f b`) and, separately, `tailrec` (bit 11).
    pub infix_fns: crate::fx_hash::HashSet<u32>,
    pub tailrec_fns: crate::fx_hash::HashSet<u32>,
    /// Annotations written on a source property's accessors, by property. A declared accessor's
    /// also land in [`Self::function_annotations`]; a default one exists only in a backend.
    pub accessor_annotations: crate::fx_hash::HashMap<crate::fir::PropertyId, AccessorAnnotations>,
    /// Checked PROPERTY-targeted applications on package declarations, including retention and
    /// erased/suppressed provenance. Storage and accessor identities do not own these payloads.
    pub package_property_annotations:
        crate::fx_hash::HashMap<crate::fir::PropertyId, PackagePropertyAnnotations>,
    /// FIELD-targeted applications on parser-hoisted `companion { ... }` properties. Metadata
    /// handoff publishes them under stable property identity before common lowering realizes the
    /// exact static storage that will own them.
    pub(crate) companion_block_field_annotations:
        crate::fx_hash::HashMap<crate::fir::PropertyId, DeclarationAnnotations>,
    /// Class identity → per-primary-constructor-parameter checked default expression (`None` =
    /// required). This is the target-neutral constructor contract. A target backend consumes it when
    /// choosing that class's physical default-argument ABI; common lowering does not distinguish value
    /// classes from ordinary classes here. Expressions use the ordinary constructor frame (`this` =
    /// value 0, parameters = 1..=n) until a backend deliberately reframes them.
    class_ctor_defaults: crate::fx_hash::HashMap<TypeName, Vec<Option<u32>>>,
    /// Overridable methods: `open`, `abstract`, a non-`final` `override` (the data-class
    /// `Object`-overrides among them), and interface members. Every other instance method is
    /// final, in an open class as much as in a final one. The JVM backend omits `ACC_FINAL` for a
    /// `FunId` in this set.
    pub open_methods: crate::fx_hash::HashSet<u32>,
    /// Kotlin visibility of methods whose declaration is not public. This is the single semantic
    /// source for method access, dispatch, metadata, parameter checks, and generated bridges;
    /// backends map it to their own access representation without parallel private/protected sets.
    pub method_visibilities: crate::fx_hash::HashMap<FunId, crate::types::Visibility>,
    /// Operations realized as a call to one exact function: value-class `-impl` calls, private getters.
    pub jvm_member_targets: crate::fx_hash::HashMap<ExprId, FunId>,
    /// Member operations tied to an exact selected declaration in this module. The target identity
    /// survives physical virtual/property realization so a backend can implement access bridges
    /// without owner/name lookup.
    pub module_member_accesses: crate::fx_hash::HashMap<ExprId, IrModuleMemberAccess>,
    /// JVM-realized protected dependency calls, keyed by the physical call operation. JVM
    /// emission turns one whose caller is outside the subclass into that subclass's `access$`
    /// bridge. This is populated only by the JVM external-call realization boundary.
    pub jvm_protected_dependency_calls: crate::fx_hash::HashMap<
        ExprId,
        crate::jvm::protected_dependency_calls::ProtectedDependencyCall,
    >,
    /// Private methods a synthesized callable-reference class calls; each gets one access bridge.
    pub function_reference_access_bridges: crate::fx_hash::HashSet<u32>,
    /// Lambda impls pre-marked `inline_only` by `mark_must_inline_lambdas` (a must-inline callee's
    /// message lambda, assumed spliced). If emission nonetheless records an `invokedynamic` for one,
    /// the two-pass driver RESCUES it — emits the method after all — so the reference never dangles.
    pub must_inline_lambdas: crate::fx_hash::HashSet<u32>,
    /// Methods kotlinc marks `ACC_SYNTHETIC` — currently a value class's `box-impl`/`unbox-impl` (the
    /// compiler-manufactured box adapters). The JVM backend ORs `0x1000` for a `FunId` in this set.
    pub synthetic_methods: crate::fx_hash::HashSet<u32>,
    /// Exact generated JVM value-class representation methods and their classfile order after the
    /// private primary constructor. The JVM value-class pass records the function identities when
    /// it creates them; emission must not recover their roles from generated method spellings.
    pub jvm_value_class_representation_order: crate::fx_hash::HashMap<u32, u8>,
    /// The static `constructor-impl` realizing each value-class constructor, with that constructor's
    /// ordinal (`0` is the primary). Its `$default` stub takes kotlinc's `DefaultConstructorMarker`.
    pub jvm_value_class_constructor_impls: crate::fx_hash::HashMap<u32, u32>,
    /// The Kotlin-level signature of each value-class method the JVM pass creates or moves onto the
    /// carrier before its main erasure (`constructor-impl`, the synthesized and user-written
    /// `equals`/`hashCode`/`toString` statics, computed accessors), recorded while still semantic.
    pub jvm_value_class_member_signatures: crate::fx_hash::HashMap<u32, IrGenericSig>,
    /// Generated JVM methods kotlinc writes without nullability annotations. The JVM value-class
    /// pass records exact function identities; common lowering does not interpret this set.
    pub jvm_nullability_unannotated_methods: crate::fx_hash::HashSet<u32>,
    /// Lambda implementations `LambdaMetafactory` cannot adapt that the JVM lambda-class pass left
    /// unrealized. Emitting one as an `invokedynamic` is an error, never a fallback.
    pub jvm_unrealized_lambda_classes: crate::fx_hash::HashSet<u32>,
    /// JVM value-class member implementations whose leading physical carrier parameter realizes a
    /// source dispatch receiver and therefore carries no nullability annotation.
    pub jvm_value_class_receiver_impls: crate::fx_hash::HashSet<u32>,
    /// The static `-impl` of each `Any` member the JVM value-class synthesis generated, by exact
    /// identity. A source-declared override is never in it.
    pub jvm_value_class_generated_any: crate::fx_hash::HashMap<u32, IrValueClassAnyMember>,
    /// The generated instance delegator paired with each value-class `Any` implementation, by exact
    /// identity. The JVM emitter uses this role for physical member/debug layout; source spelling is
    /// never used to rediscover a synthesized method.
    pub jvm_value_class_any_delegators: crate::fx_hash::HashMap<u32, IrValueClassAnyMember>,
    /// Methods kotlinc marks `ACC_BRIDGE` (0x40) — e.g. a `@Serializable` serializer's
    /// `typeParametersSerializers`. The JVM backend ORs `0x40` for a `FunId` in this set.
    pub bridge_methods: crate::fx_hash::HashSet<u32>,
    /// Per-method `(param index, boxed type)` for DEFAULTED params whose value class's carrier accepts
    /// null: the base method unboxes them; its `$default` stub and call sites keep them boxed (kotlinc).
    pub default_stub_boxed_params: crate::fx_hash::HashMap<u32, Vec<(usize, crate::types::Ty)>>,
    /// The subset declared in this MODULE's SOURCE (this file or a sibling). Whether such a class ends up
    /// carrying an `@Metadata` record is decided by its own emit, so a record here cannot assume it does —
    /// unlike a CLASSPATH value class, whose value-class-ness is itself decoded from that record.
    pub module_source_value_classes: crate::fx_hash::HashSet<TypeName>,
    /// Current-module source value classes whose stable declaration shape is supported by the class
    /// metadata writer. This is frozen from Pass-1 headers before bodies stream, allowing one source
    /// file to publish a signature mentioning a sibling value class without retaining or reopening
    /// that sibling's body.
    pub module_readable_value_classes: crate::fx_hash::HashSet<TypeName>,
    /// Internal names of classes kotlinc marks `ACC_SYNTHETIC` (0x1000) on the class itself — e.g. a
    /// `@Serializable` class's generated `$$serializer` object.
    synthetic_classes: crate::fx_hash::HashSet<TypeName>,
    /// Internal names of classes a compiler plugin generates with no Kotlin declaration behind
    /// them, such as Compose's `ComposableSingletons$<File>Kt`. No declaration record describes
    /// them, and kotlinc writes them a synthetic-class `@Metadata` recording their visibility.
    declarationless_classes: crate::fx_hash::HashMap<TypeName, IrDeclarationlessVisibility>,
    /// Provenance and initialization placement for statics generated without a Kotlin declaration.
    generated_static_facts: crate::fx_hash::HashMap<u32, generated_members::GeneratedStaticFacts>,
    /// `FunId`s of methods carrying a `Deprecated` classfile attribute (from `@Deprecated`) — e.g. a
    /// `@Serializable` class's `get<Prop>$annotations()` markers, which kotlinc deprecates HIDDEN. ASM
    /// surfaces the attribute as `ACC_DEPRECATED` (0x20000) in the access int, so the ABI gate compares it.
    pub deprecated_methods: crate::fx_hash::HashSet<u32>,
    /// Internal names of classes carrying a `Deprecated` classfile attribute (from `@Deprecated`) — e.g. a
    /// `@Serializable` class's generated `$$serializer` object, which kotlinc deprecates HIDDEN.
    deprecated_classes: crate::fx_hash::HashSet<TypeName>,
    /// Target-neutral declaration and selected-call facts for constructors that mention value classes.
    value_class_constructor_facts: value_class_constructors::ValueClassConstructorFacts,
    /// Lambda impl functions that are INLINE-ONLY — their body has a non-local `return` (returning from
    /// the enclosing function), which is valid only when the lambda is spliced at the call site, never as
    /// a standalone closure method (a non-local return can't compile to a separate method — its `areturn`
    /// would carry the enclosing fn's return type, mismatching the lambda's). The splice reads the
    /// lambda's `inline_body`, not this method, so the backend must NOT emit a `FunId` in this set.
    pub inline_only_fns: crate::fx_hash::HashSet<u32>,
    /// Retained inline declarations from another source unit, materialized only as call-site
    /// cloning templates in the active common-IR arena. They are never emitted as declarations in
    /// this file, and a non-inlined fallback keeps its stable module callable edge.
    pub foreign_inline_templates: crate::fx_hash::HashSet<u32>,
    /// Top-level functions declared `inline`. This is a source-semantic fact; each backend decides
    /// how an inline declaration is represented (the JVM emitter, for example, adds kotlinc's
    /// `$i$f$<name>` local marker to emitted non-suspend bodies).
    pub top_level_inline_functions: crate::fx_hash::HashSet<u32>,
    /// `FunId`s of `suspend fun`s, tagged by common lowering. The coroutine pass (`jvm::suspend`) owns the
    /// whole transform: it rewrites each to the continuation-passing-style ABI (an extra
    /// `kotlin.coroutines.Continuation` parameter, return type erased to `Object`) and, for a function
    /// with suspension points, builds the state machine + continuation class. Common lowering keeps a
    /// `suspend fun` plain, mirroring how value classes stay plain until their target pass.
    pub suspend_funs: Vec<u32>,
    /// The stdlib declarations the coroutine lowering of this file calls, selected by the handoff
    /// for a file that declares a suspend function. `None` when the file has none or the
    /// compilation's classpath does not declare them.
    pub coroutine_runtime: Option<IrCoroutineRuntime>,
    /// The stdlib declarations range realization calls on its own, selected by the handoff.
    pub range_runtime: IrRangeRuntime,
    /// Functions that exist only to forward an interface member to its delegate (`: I by d`).
    /// A suspend forwarder threads its own continuation into that one call. It is not a user tail
    /// call: a reference-carrier value class still forwards, and the backend checkcasts the carrier
    /// after returning `COROUTINE_SUSPENDED` unchanged.
    pub interface_delegation_forwarders: crate::fx_hash::HashSet<u32>,
    /// For each interface-delegation forwarder (a property's accessors included), the delegation
    /// that generated it. A backend that orders a delegation's members by a platform fact reads
    /// it; no other phase does.
    pub interface_delegation_origins: crate::fx_hash::HashMap<u32, IrInterfaceDelegationOrigin>,
    /// `FunId`s the source declared `tailrec` that KOTLIN loops and the checked lowering does not.
    /// The declaration promises constant stack and the body still recurses, so a backend that
    /// cannot supply the guarantee itself must decline the function rather than emit a program that
    /// overflows the stack at a depth the source expects to survive. (The JVM lane reaches the same
    /// conclusion by skipping the file in `ir_lower`; this table is how the CHECKED lowering states
    /// the same fact to its own consumers.)
    ///
    /// Only the context-parameter shape qualifies. A `tailrec` that was loop-transformed is absent,
    /// and so are the two shapes that look like failures and are not: an overridable member, which
    /// kotlinc refuses to loop as well, and a self-call the sweep leaves behind, which kotlinc also
    /// leaves — it reports NON_TAIL_RECURSIVE_CALL for exactly those and emits the call.
    pub unlooped_tailrec: crate::fx_hash::HashSet<u32>,
    /// Methods the source declares WITHOUT `override` — a fresh declaration rather than an override of a
    /// supertype member. A language fact nothing else in the IR records: `IrFunction` carries a signature,
    /// not the modifier, and a SYNTHESIZED method (absent here) is deliberately indistinguishable from an
    /// override, since both can legitimately be reached through a supertype's descriptor. The JVM bridge
    /// pass needs it to refuse to point a supertype's descriptor at a same-named fresh declaration.
    pub fresh_method_decls: Vec<u32>,
    /// Each rewritten `suspend fun`'s DECLARED signature `(params, ret)`, captured by the coroutine
    /// pass just before it appends the `Continuation` and erases the return. `@Metadata` and the JVM
    /// generic `Signature` both describe the function in Kotlin terms — `suspend fun f(a: String)`,
    /// not `f(String, Continuation): Object` — so both need the signature the CPS rewrite consumed.
    pub suspend_declared_sigs: crate::fx_hash::HashMap<u32, (Vec<Ty>, Ty)>,
    /// Each function the value-class pass rewrote, keyed by `FunId` → its DECLARED `(name, params,
    /// ret)` before the pass mangled the name and erased the value classes to their underlying types.
    /// `@Metadata` names the Kotlin function and its declared parameter types (`ItemId`, not
    /// `String`); the mangled name and erased descriptor ride along as a `JvmMethodSignature`. Captured
    /// before the CPS rewrite, so a function that is both `suspend` and value-class-typed reports the
    /// fully declared signature here rather than the half-lowered one.
    pub vc_declared_sigs: crate::fx_hash::HashMap<u32, (String, Vec<Ty>, Ty)>,
    /// Each function whose JVM name the value-class pass chose (a `-<hash>` mangle, a member's
    /// `-impl`, a constructor's `constructor-impl`). Only that pass writes it; kotlinc names the
    /// callables it lifts out of such a function after this name.
    pub value_class_renamed_functions: crate::fx_hash::HashSet<FunId>,
    /// The `-<hash>` suffix the value-class pass appended to a function that is not a value class's
    /// own member. kotlinc's inline-class lowering renames that IR function to its source name plus
    /// this suffix, whatever `@JvmName` later makes of the JVM method, and names an extension
    /// receiver after that IR name.
    pub value_class_mangle_suffixes: crate::fx_hash::HashMap<FunId, String>,
    /// Top-level source declaration id → its exact IR function id. Metadata emission uses this
    /// checked declaration handoff to find a value-class-rewritten physical realization; it must
    /// never reconstruct an overload by matching source names and arity.
    pub top_level_function_fids: crate::fx_hash::HashMap<u32, u32>,
    /// Exact IR function ids of public inline declarations. A synthesized class referenced from one
    /// of these bodies must be public because the body can be spliced into another package/module.
    /// Lowering carries the current [`IrFunctionScope`] rather than recovering this fact from a name.
    pub public_inline_functions: crate::fx_hash::HashSet<u32>,
    /// Each `suspend fun` whose logical return is a non-null value class, mapped to the exact
    /// representation selected by the target value-class pass for the CPS boundary.
    pub value_class_suspend_returns: crate::fx_hash::HashMap<u32, IrValueClassSuspendResult>,
    /// Cross-unit counterpart of [`Self::value_class_suspend_returns`], keyed by the exact checked
    /// suspension call expression.
    pub value_class_suspend_calls: crate::fx_hash::HashMap<ExprId, IrValueClassSuspendResult>,
    /// `ExprId` of each direct call to a `suspend fun` → the callee's LOGICAL return type (the source
    /// return, before CPS erasure to `Object`), recorded from the checked FIR call target: the
    /// cross-unit complement of `suspend_funs`, for a callee in ANOTHER file or a dependency.
    pub suspend_calls: crate::fx_hash::HashMap<u32, Ty>,
    /// A dependency suspend call after CPS rewriting → the exact checked source call application
    /// before its physical continuation parameter and `Any?` result were added. The selected
    /// declaration and substitutions remain available for provider authentication while targets
    /// separately consume the transformed `Callee::External` as the physical call ABI.
    pub suspend_call_declarations: crate::fx_hash::HashMap<ExprId, Callee>,
    /// Each suspend literal an emitted inline call binds to an inline parameter → where its body
    /// runs: in the caller's frame, in an object the callee constructs, or nowhere. Decided before
    /// coroutine lowering, from the callee's compiled body where the callee is spliced from one.
    pub suspend_lambda_placements: crate::fx_hash::HashMap<ExprId, InlineLambdaPlacement>,
    /// A cross-unit suspend call → the declared results of the declarations its callee overrides,
    /// nearest first, when it overrides any: how its result crosses the continuation is the target's.
    pub suspend_call_overridden_results: crate::fx_hash::HashMap<ExprId, Box<[Ty]>>,
    /// Non-call expressions whose evaluation is a coroutine SUSPENSION POINT → their logical result
    /// type. Unlike [`Self::suspend_calls`], these nodes do not name a callee and must not have a
    /// continuation argument appended by the coroutine pass. The motivating intrinsic is an inlined
    /// `suspendCoroutineUninterceptedOrReturn` block: lowering has already materialized its continuation
    /// use inside the block, while the coroutine pass still splits and resumes around it as one atomic
    /// point, never mistaking it for a cross-unit call merely because both can suspend.
    pub intrinsic_suspension_points: crate::fx_hash::HashMap<u32, IrIntrinsicSuspensionPoint>,
    /// `FunId` → the backend-agnostic generic-signature SHAPE of a type-parameterized function. The JVM
    /// backend formats this into a `Signature` attribute; the IR itself holds no target descriptors.
    pub signatures: crate::fx_hash::HashMap<u32, IrGenericSig>,
    /// Exact non-local type-parameter declarations referenced by a generic callable's own bounds.
    /// Common lowering resolves each identity in the callable's declaration scope and closes over
    /// further bound references, so a backend never reconnects `<T : S>` by source spelling.
    pub callable_bound_type_parameters: crate::fx_hash::HashMap<FunId, Vec<IrTypeParameter>>,
    /// Class MEMBERS whose semantic parameter/return types mention an ENCLOSING-CLASS type parameter
    /// (`open class Base<T> { open fun choose(value: T): T }`): fid → (semantic params, semantic ret).
    /// The erased [`IrFunction`] carries `Any`, and `signatures` only describes function-OWNED type
    /// parameters — without this record the class `@Metadata` publishes `choose(Any): Any` and a
    /// consumer rejects a `Base<String>` override with "return type mismatch".
    pub member_semantic_sigs: crate::fx_hash::HashMap<u32, (Vec<Ty>, Ty)>,
    /// Kotlin declaration visibility by `(class internal name, property name)`. This is distinct from
    /// the backing field's JVM visibility.
    pub prop_visibilities: crate::fx_hash::HashMap<(String, String), crate::types::Visibility>,
    /// Kotlin declaration visibility per CLASS — `@Metadata` `Class.flags` must carry it
    /// (`internal class Hidden` writes explicit visibility 0) so a consumer enforces the module
    /// boundary; absent = public (the historical assumption).
    pub class_visibilities: crate::fx_hash::HashMap<TypeName, crate::types::Visibility>,
    /// 1-based source line of a class's primary-ctor closing `)` — kotlinc maps the ctor
    /// `$default` overload's `return` to it. Absent = single-line/unknown (the one-entry table).
    pub ctor_close_lines: crate::fx_hash::HashMap<TypeName, u32>,
    /// 1-based source line where a class's written primary constructor starts (its first
    /// modifier, annotation, `constructor` keyword, or `(`). kotlinc maps the constructor's
    /// trailing `return` to it. Absent = no written primary constructor.
    pub ctor_open_lines: crate::fx_hash::HashMap<TypeName, u32>,
    /// The declaration-owned source lines of each SECONDARY constructor, by its stable declaration.
    /// The declaration metadata handoff records them while the parser unit is live; lowering copies
    /// them onto the constructor it builds, which happens after that unit's syntax is gone.
    pub secondary_ctor_lines:
        crate::fx_hash::HashMap<crate::fir::DeclarationId, IrSecondaryCtorLines>,
    /// Declared PRIMARY-constructor visibility per class (`class C protected constructor(…)`);
    /// absent = public, or private for a singleton, whose constructor only a generated singleton
    /// records as public. It sets `@Metadata` `Constructor.flags` and the JVM access.
    pub ctor_visibilities: crate::fx_hash::HashMap<TypeName, crate::types::Visibility>,
    /// The checker's return-value status of each class's PRIMARY constructor; absent = unspecified.
    /// It sets `@Metadata` `Constructor.flags`.
    pub ctor_return_value_statuses:
        crate::fx_hash::HashMap<TypeName, crate::types::ReturnValueStatus>,
    /// Declaring class to indices in `statics` for class properties whose JVM field is static.
    pub declared_class_statics: crate::fx_hash::HashMap<TypeName, Vec<u32>>,
    /// (class internal name, property name) → 1-based source line of a BODY property's declaration.
    /// kotlinc attributes both the property's getter and its constructor-side initializer to this line.
    pub prop_decl_lines: crate::fx_hash::HashMap<(TypeName, String), u32>,
    /// The source position of every function declaration (`src/ir/function_positions.rs`).
    pub(crate) function_positions: function_positions::IrFunctionPositions,
    /// The declaration facts of every function, by [`FunId`] (`src/ir/function_facts.rs`).
    pub function_facts: FunctionFactColumn,
    /// The declared parameter facts of every function (`src/ir/declared_parameters.rs`).
    pub(crate) declared_parameters: declared_parameters::IrDeclaredParameterColumn,
    /// Class fq-internal-name → its generic-signature SHAPE (type parameters + bounds), for a generic
    /// class. The JVM backend formats it into the class `Signature` attribute.
    class_signatures: crate::fx_hash::HashMap<TypeName, IrGenericSig>,
    /// Declared self applications in the checker's complete own-and-captured parameter order.
    /// Source method exports consume these facts before target realization.
    declared_class_self_types: crate::fx_hash::HashMap<TypeName, Ty>,
    /// A generated class's signature after its plugin's IR lowering, where that differs from the
    /// declaration in [`Self::class_signatures`] that metadata records. The classfile is written
    /// from the lowered one.
    lowered_class_signatures: crate::fx_hash::HashMap<TypeName, IrGenericSig>,
    /// Class fq-internal-name → `(field name, type-parameter name)` for each field whose declared type
    /// is a bare type parameter (`class Pair<A, B>(val a: A)` → `[("a", "A")]`). The JVM backend formats
    /// each into a field `Signature` (`TA;`). Backend-agnostic: only the type-parameter name is stored.
    field_signatures: crate::fx_hash::HashMap<TypeName, Vec<(String, String)>>,
    /// Value classes REFERENCED in this file but declared elsewhere (fq identity → declared
    /// underlying semantic type): sibling-file declarations and dependencies share this one table.
    /// Checked classifier facts populate it before plugins run, and a representation backend may
    /// extend it while inventorying the rest of the file. A value class the type model carries as a
    /// native scalar (the unsigned integers) is recorded like any other; its representation is the
    /// backend's question.
    external_value_classes: crate::fx_hash::HashMap<TypeName, Ty>,
    /// The declarations of [`Self::external_value_classes`] as their providers published them: the
    /// underlying type over the declaration's own type parameters.
    external_value_class_declarations:
        crate::fx_hash::HashMap<TypeName, crate::types::DeclaredValueClass>,
    /// Expression identity → `(declared value-class name, erased underlying type)` for a construction
    /// rewritten in place by the JVM value-class pass. This records semantic origin rather than the
    /// generated helper's spelling: a source `new` remains distinguishable from an unrelated static call
    /// whose user-written name happens to resemble a backend helper. Consumers must treat the entry as
    /// valid only while the rewritten expression remains at the same arena index.
    erased_value_constructions: crate::fx_hash::HashMap<ExprId, (TypeName, Ty)>,
    /// Checked [`crate::types::ClassifierRole`] of each referenced classifier that has one.
    classifier_roles: crate::fx_hash::HashMap<TypeName, crate::types::ClassifierRole>,
    /// Call `ExprId` → checked reified-type substitutions for a classpath inline declaration whose
    /// compiled body a target may splice. The values stay backend-agnostic [`Ty`]s here. At the JVM
    /// boundary, a concrete value becomes a class-pool operand while a reified parameter of the host
    /// declaration keeps the callee's `reifiedOperationMarker` for the host's caller to specialize.
    /// This is the classpath analogue of the IR inliner's same-file `reified_subst`.
    pub reified_call_subst: crate::fx_hash::HashMap<u32, Vec<(String, Ty)>>,
    /// Call `ExprId` → what a plugin substitutes for its markers in the compiled body the call
    /// inlines, one operand per reified type parameter the plugin answers for. A backend emits the
    /// operand where the body's marker stood; the inliner it hands the code to never learns what the
    /// marker meant.
    pub reified_plugin_markers: crate::fx_hash::HashMap<u32, Vec<IrReifiedPluginMarker>>,
    /// The JVM reified-operation markers recorded per catch and per array creation.
    pub reified_markers: reified_markers::ReifiedMarkers,
    lambda_exits: lambda_exits::LambdaExits,
    /// Call `ExprId` → every checked type argument of a classpath inline declaration, under the
    /// dependency metadata's formal name. JVM anonymous-object regeneration specializes generic
    /// class signatures with this full map; runtime reified operations use the narrower map above.
    pub inline_call_type_arguments: crate::fx_hash::HashMap<u32, Vec<(String, Ty)>>,
    /// Exact methods the serialization plugin generated for a class's caches: the child cache's
    /// factories and accessor, and an abstract class's cached-serializer initializer and accessor.
    ///
    /// kotlinc's member order for a `@Serializable` class puts the deserialization `<init>`
    /// directly after `write$Self`, and those cache members after it. They carry no source order or source-callable generic signature; this identity set
    /// lets the JVM boundary realize both facts without treating every synthetic method alike.
    pub serialization_cache_methods: crate::fx_hash::HashSet<u32>,

    /// Extension-call `ExprId` → the extension's DECLARED (un-erased) receiver source type, forwarded
    /// verbatim from the checked callable's `source_receiver`. Common lowering records it with no
    /// value-class reasoning; the value-class pass reads it to decide box/unbox at the receiver. The signal
    /// distinguishes `fun Result<T>.getOrThrow()` (receiver `kotlin/Result` — a value class whose facade
    /// method takes the UNBOXED underlying, so a `Boxed` receiver unboxes) from a generic `fun <T> T.foo()`
    /// (receiver a type variable — erases to `Object`, receiver stays boxed) even though both erase
    /// identically in the JVM descriptor. Only concrete declared receivers are recorded (a `Var` receiver
    /// is `None` at the source and never inserted).
    pub ext_call_source_receiver: crate::fx_hash::HashMap<u32, Ty>,
    /// Dependency call expression to the exact singleton receiver selected by checked FIR.
    /// Declaration providers publish an undecorated base record; the backend handoff freezes this
    /// per-edge decision instead of collapsing inherited selections by declaration identity or
    /// recovering it from an IR receiver/declaration spelling.
    pub external_singleton_dispatches: crate::fx_hash::HashMap<ExprId, TypeName>,
    /// Dependency-support function -> the exact extension receiver its serialized body does not
    /// read. A target may pass an inert carrier only when the checked call supplies a singleton of
    /// this exact type; every ordinary receiver expression remains evaluated.
    pub(crate) singleton_extension_unread_receivers: crate::fx_hash::HashMap<FunId, Ty>,
    /// JVM call expression → exact physical realization inherited through its checked override
    /// target. A JVM planning pass selects this from provider-published candidates and stable
    /// function/property override identities; emission never scans source/member spellings.
    pub jvm_overridden_call_realizations:
        crate::fx_hash::HashMap<ExprId, crate::libraries::OverriddenCallRealization>,
    /// JVM call to a public inline member, realized as its inline handle → the virtual call its
    /// dispatch-owner selection realized, which the call is when the splicer declines the body.
    pub jvm_inline_member_dispatch: crate::fx_hash::HashMap<ExprId, Callee>,
    /// Exact provider-selected language-member roles retained on their call expressions. This is
    /// declaration identity data, not a spelling-based backend lookup.
    pub semantic_call_roles: crate::fx_hash::HashMap<ExprId, crate::types::SemanticCallRole>,
    /// See [`external_overrides::ExternalOverriddenDeclarations`].
    pub external_overridden_declarations: external_overrides::ExternalOverriddenDeclarations,
    /// Builtin override implementations computed by the checker for selected external members.
    /// Backends consume this fact table without traversing the source member hierarchy.
    pub(crate) external_builtin_implementations:
        crate::fx_hash::HashMap<ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>>,
    /// The dependency member declarations this file emits as methods of a class it materializes,
    /// so an override edge naming one is an override of a method of this file.
    pub dependency_methods: crate::fx_hash::HashMap<crate::fir::ExternalCallableId, FunId>,
    /// Current-module functions that play a language role through the declaration they override
    /// (an override of `Any.toString`), as the frontend's override resolution published them.
    pub callable_semantic_roles:
        crate::fx_hash::HashMap<crate::fir::CallableId, crate::types::SemanticCallRole>,
    /// Member call or property access `ExprId` → the classifier its dispatch receiver statically
    /// has, after smart casts: the class the member was selected through, whether this module or a
    /// dependency declares it. A type-parameter receiver records nothing. What a target names for
    /// the call is its own decision.
    pub dispatch_classes: crate::fx_hash::HashMap<ExprId, TypeName>,
    /// Call `ExprId` → the callee's DECLARED (un-erased, pre-substitution) return type, forwarded
    /// verbatim from the checked external call's `declared_ret`. Common lowering records it with no
    /// value-class reasoning; the value-class pass reads it to decide the RESULT's
    /// representation, exactly as `ext_call_source_receiver` does for the receiver.
    ///
    /// The distinction it carries cannot be recovered from the descriptor: a value class returned by
    /// declaration (`A.create(): A<String>`, whose mangled method hands back the erased carrier) and
    /// the same value class arriving BOXED out of a generic slot (`List<TokenBox>.get`) both
    /// spell `()Ljava/lang/Object;`. The declaration separates them — `create` declares `A`, while
    /// `get` declares the type parameter `E`, which remains a type-parameter identity rather than
    /// classifying as a value class. Only NON-NULL declared returns are recorded: a nullable value
    /// class really is boxed.
    ///
    /// A property read with no getter call (a checked read or a `GetField`) is recorded the same
    /// way, so the declaration's result type survives where a target's storage type differs.
    pub call_declared_ret: crate::fx_hash::HashMap<u32, Ty>,
    /// The `ImplicitCoercion`s FIR lowering places between a call's or property read's declared
    /// result and its use-site substitution (`fun <T> f(): T` read as `Int`). Which coercion a node is comes from
    /// where it was lowered, not from its shape: an adaptation or widening over the same call is
    /// another coercion. A target decides whether the conversion crosses a physical result slot.
    pub declaration_result_coercions: crate::fx_hash::HashSet<ExprId>,
    /// The `ImplicitCoercion` JVM dependency-call realization places between a provider's physical
    /// result and the checked semantic result, keyed by that coercion. Like
    /// `declaration_result_coercions`, the mark comes from where the boundary was made.
    pub jvm_external_result_coercions: crate::fx_hash::HashSet<ExprId>,
    /// Conversions from an erased JVM storage slot to the value type owned by the load. A later
    /// consumer may erase its parameter again, but the storage load has its own conversion.
    pub jvm_storage_coercions: crate::fx_hash::HashSet<ExprId>,
    /// Call-owned supplied-argument edges whose declaration parameters mention type parameters.
    /// A target may adapt only these exact edges, and only when its own carrier rules select them.
    pub declaration_argument_boundaries:
        crate::fx_hash::HashMap<ExprId, Box<[IrDeclarationArgumentBoundary]>>,
    /// Realized dependency-call `ExprId` → declaration parameter types in the order of the call's
    /// ordinary argument vector. These are copied from the provider record selected by FIR, never
    /// reconstructed from a name or descriptor. A backend representation pass needs this sparse fact
    /// only where source and physical shapes are ambiguous—for example, both a direct `Result<T>`
    /// parameter and a generic `T` parameter erase to JVM `Object`, but only the latter takes a box.
    /// Dispatch receivers stay separate; a static realization prepends its selected receiver.
    pub call_declared_params: crate::fx_hash::HashMap<u32, Box<[Ty]>>,
    /// Call `ExprId` → JVM parameter types in declaration order. Semantic `call_declared_params`
    /// stay the Kotlin types; this plan is only the physical slot a selected argument edge is
    /// adapted to. Mask and marker operands are not entries.
    pub physical_call_parameters: crate::fx_hash::HashMap<ExprId, Box<[Ty]>>,
    /// Realized suspend dependency call `ExprId` → the type its selected declaration gives the
    /// physical continuation parameter. A call with no entry takes the standard `Continuation`.
    pub continuation_parameter_types: crate::fx_hash::HashMap<ExprId, Ty>,
    /// Construction `ExprId` → the selected module constructor.
    pub construction_targets: crate::fx_hash::HashMap<ExprId, IrConstructorTarget>,
    /// Realized static call `ExprId` → the operand index its extension receiver was placed at. A
    /// JVM inliner reads an extension receiver differently from the parameters after it.
    pub static_extension_receivers: crate::fx_hash::HashMap<u32, u32>,
    /// Call `ExprId` → how the inline declaration it calls takes the mask of the defaults the call
    /// omits: as an ordinary parameter its own body tests, with no `$default` bridge.
    pub inline_default_masks: crate::fx_hash::HashMap<ExprId, IrInlineDefaultMask>,
    /// Realized inline-call `ExprId` → each call operand's parameter `crossinline`/`noinline`
    /// modifier, published after the physical receiver operands are inserted.
    pub call_inline_modifiers:
        crate::fx_hash::HashMap<u32, Box<[crate::types::InlineParameterModifier]>>,
    /// Stable property-operation identity → the declaration's semantic value type before
    /// use-site generic substitution. Resolution knows this fact uniformly for every source owner;
    /// recording it here lets a backend derive the physical accessor boundary without asking whether
    /// the declaration came from this file, a sibling file, or a dependency. This deliberately carries
    /// no accessor spelling or target descriptor. As with the JVM realization table below, the stable
    /// operation identity survives backend rewrites that move a property node to another arena slot.
    pub property_declaration_types: crate::fx_hash::HashMap<u32, Ty>,
    /// A call expression the JVM serialization plugin bound to one synthesized property
    /// accessor, by class and property index. The value-class pass renames only these calls
    /// when it mangles that accessor. Other calls that share a JVM spelling stay bound to
    /// their own declarations.
    pub synthesized_accessor_calls: crate::fx_hash::HashMap<ExprId, SynthesizedAccessorCall>,
    /// A call realized as a private member property's static accessor, with the facts the
    /// value-class pass realizes its physical name and descriptor from.
    pub private_property_accessor_calls:
        crate::fx_hash::HashMap<ExprId, PrivatePropertyAccessorCall>,
    /// Stable property-operation identity → checker-selected accessor identity and physical return.
    /// This is a semantic selection, distinct from any backend rewrite of its platform spelling.
    pub property_selected_accessors: crate::fx_hash::HashMap<u32, (String, Ty)>,
    /// Stable property-operation identity → the exact provider accessor selected by checked FIR.
    /// The identity is target-neutral and opaque; only the owning backend may decode it into a
    /// storage or invocation realization.
    pub property_external_accessors: crate::fx_hash::HashMap<u32, crate::fir::ExternalCallableId>,
    /// Stable property-operation identity → JVM accessor spelling and physical property-value type,
    /// selected by the value-class pass for an owner in another source file. The common node keeps the
    /// Kotlin name and logical type; this backend side table carries the declaration-less target
    /// realization only after the JVM pass has enough erasure information. It is deliberately not keyed
    /// by expression arena index because boxing and identity rewrites can move a node.
    pub property_accessor_jvm_realizations: crate::fx_hash::HashMap<u32, (String, Ty)>,
    /// Lifted-lambda function id → the parameter INDEX at which the lambda's OWN parameters begin (its
    /// captured variables occupy the lower indices). A lambda's own parameters arrive through the
    /// `FunctionN` generic (`Object`) invoke slot, so a reference-underlying value-class parameter is
    /// BOXED there — the value-class pass reads this to type such a slot as the boxed value class (so
    /// `it.getOrThrow()` unboxes it), without the lowerer probing value-class-ness itself.
    pub lambda_own_params_from: crate::fx_hash::HashMap<u32, u32>,
    /// Lambda implementation id → the body's own inferred result when the selected language
    /// level keeps that type as the implementation signature (before 2.4). Absence at current
    /// levels is the checked decision to use the caller-facing result. A backend consumes this
    /// semantic fact without receiving a second language-version switch.
    pub lambda_inferred_results: crate::fx_hash::HashMap<FunId, Ty>,
    /// Lifted-lambda function id → the DECLARED parameter types and return type of the user
    /// `fun interface` method the lambda was SAM-converted to. Absent for a plain `FunctionN` lambda,
    /// whose `invoke` slots are all generic. The distinction only matters to a target that erases
    /// some declared types away (the JVM's value classes): a generic slot carries a value class
    /// BOXED, while a slot the SAM method spells as the value class itself carries the erased
    /// underlying — so the lambda's impl method must match whichever the interface actually declares.
    /// The lowerer records the declaration; deciding what erases is the backend pass's job.
    pub lambda_sam_signature: crate::fx_hash::HashMap<u32, (Vec<Ty>, Ty)>,
    /// Lifted-lambda function id → JVM-physical SAM method parameters and result after value-class
    /// representation has been chosen. Common lowering never populates this table: it retains only
    /// [`Self::lambda_sam_signature`]'s semantic declaration. The JVM value-class pass derives this
    /// realization so emission does not mistake a value-class spelling (`Token`) for the interface
    /// slot that actually exists (`String`, `int`, …).
    pub lambda_sam_jvm_signature: crate::fx_hash::HashMap<u32, (Vec<Ty>, Ty)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrTypeAliasFormal {
    /// Name written by the source declaration and emitted in Kotlin metadata.
    pub source_name: String,
    /// Stable semantic identity carried by every resolved occurrence in the expansion.
    pub semantic_name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrTypeAlias {
    pub name: String,
    pub formals: Vec<IrTypeAliasFormal>,
    pub expansion: Ty,
    pub visibility: crate::types::Visibility,
    pub expansion_spelling: crate::spelling::Spelled,
    pub source_order: u32,
    /// The checked applications written on the alias. Handoff fills them for a top-level alias;
    /// a backend that has no place for them on its target ignores the field.
    pub annotations: DeclarationAnnotations,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrAppliedClassifier {
    pub classifier: TypeName,
    pub applied: Ty,
    pub depth: u32,
}

impl IrFile {
    /// Whether atomicfu rejects atomic function and constructor parameter types.
    pub fn atomicfu_checks_value_parameters(&self) -> bool {
        !self
            .reference
            .has(crate::kotlin_version::Quirk::AtomicfuAllowsAtomicValueParameters)
    }

    /// Whether a constant operation whose floating result is NaN folds to that constant, as
    /// kotlinc before 2.5 does ([`crate::kotlin_version::Quirk::NanResultFoldedToConstant`]).
    pub fn folds_nan_results(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NanResultFoldedToConstant)
    }

    /// Whether the IR constant folder folds `Char.code` of a constant, as kotlinc before 2.5 does
    /// ([`crate::kotlin_version::Quirk::CharCodeOfConstantIsFolded`]).
    pub fn folds_inlined_conversions(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::CharCodeOfConstantIsFolded)
    }

    /// Whether the IR constant folder folds a numeric `inc`, `dec` or conversion step of a constant
    /// ([`crate::kotlin_version::Quirk::NumericStepCallsAreFolded`]).
    pub(crate) fn folds_numeric_steps(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NumericStepCallsAreFolded)
    }

    /// Whether unbound callable references can move into parameter order with stable operands.
    pub(crate) fn moves_unbound_callable_references_when_reordering(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NamedArgumentsMoveUnboundCallableReferences)
    }

    /// Whether atomicfu checks every enclosing classifier when it checks a property's visibility.
    pub(crate) fn atomicfu_checks_effective_property_visibility(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::AtomicfuChecksEffectivePropertyVisibility)
    }

    /// Whether this file is a Kotlin script, which compiles to its script class.
    pub fn is_script(&self) -> bool {
        self.classes.iter().any(|class| class.is_script)
    }

    /// The checked FIR origin of an expression lowering recorded one for; `None` for a node a
    /// later pass built.
    pub fn node_origin(&self, expression: ExprId) -> Option<crate::fir::OriginId> {
        self.fir_origins
            .get(&expression)
            .map(|origin| origin.fir_origin())
    }

    /// The name of `function` that its inline marker is named from: its own, or the name a
    /// multifile part's private function had before the part suffixed it.
    pub fn name_before_part_suffix(&self, function: FunId) -> &str {
        self.multifile_private_names
            .get(&function)
            .map_or(&self.functions[function as usize].name, |name| name)
    }

    /// The name of `function` that its synthetic accessor is named from. kotlinc names a multifile
    /// part's private function's accessor after its Kotlin name, except a suspend function's,
    /// which follows the suffixed JVM name of the method its state machine is built on.
    pub fn accessor_base_name(&self, function: FunId) -> &str {
        if self.suspend_funs.contains(&function) {
            &self.functions[function as usize].name
        } else {
            self.name_before_part_suffix(function)
        }
    }

    /// A method's Kotlin declaration visibility. Public is the compact default for generated and
    /// ordinary declarations; every non-public source or generated method is recorded explicitly.
    pub fn method_visibility(&self, function: FunId) -> crate::types::Visibility {
        self.method_visibilities
            .get(&function)
            .copied()
            .unwrap_or(crate::types::Visibility::Public)
    }

    pub fn set_method_visibility(&mut self, function: FunId, visibility: crate::types::Visibility) {
        if visibility.is_public() {
            self.method_visibilities.remove(&function);
        } else {
            self.method_visibilities.insert(function, visibility);
        }
    }
    pub fn with_package(package: Option<String>) -> Self {
        IrFile {
            package,
            ..Default::default()
        }
    }

    pub fn class_const(&mut self, internal: Option<&str>) -> ExprId {
        self.class_const_name(internal.map(crate::types::type_name))
    }

    /// A class literal whose classifier is already resolved.
    pub fn class_const_name(&mut self, internal: Option<TypeName>) -> ExprId {
        self.add_expr(IrExpr::ClassConst { internal })
    }

    pub fn external_static_field(
        &mut self,
        owner: &str,
        name: impl Into<String>,
        descriptor: impl Into<String>,
    ) -> ExprId {
        self.external_static_field_name(crate::types::type_name(owner), name, descriptor)
    }

    /// A static field read whose owner is already resolved.
    pub fn external_static_field_name(
        &mut self,
        owner: TypeName,
        name: impl Into<String>,
        descriptor: impl Into<String>,
    ) -> ExprId {
        self.add_expr(IrExpr::ExternalStaticField {
            owner,
            name: name.into(),
            descriptor: descriptor.into(),
        })
    }

    pub fn external_static_instance(
        &mut self,
        owner: &str,
        ty: &str,
        field: impl Into<String>,
    ) -> ExprId {
        let owner = crate::types::type_name(owner);
        let ty = crate::types::type_name(ty);
        self.add_expr(IrExpr::ExternalStaticInstance {
            owner,
            ty,
            field: field.into(),
        })
    }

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

    /// The in-IR (same-file) `ClassId` for `internal`, or `None` when the name is an external/other-module
    /// class not compiled in this file. The bridge from the unified [`IrExpr::New`]'s owner name back to a
    /// `ClassId` for consumers that need the in-IR class (emit, function/property-reference detection).
    pub fn class_id_by_name(&self, internal: TypeName) -> Option<ClassId> {
        self.classes
            .iter()
            .position(|c| c.fq_name == internal)
            .map(|i| i as ClassId)
    }

    pub fn param_defaults(&self, fid: u32) -> Option<&Vec<Option<ExprId>>> {
        self.function_facts.param_defaults(fid)
    }
    pub fn has_param_defaults(&self, fid: u32) -> bool {
        self.param_defaults(fid).is_some()
    }
    /// Whether `fid`'s registered defaults are STUB-ONLY (see [`FnParamInfo::stub_only`]): call-site
    /// routing that would evaluate or delegate to them outside the `$default` stub must decline.
    pub fn param_defaults_stub_only(&self, fid: u32) -> bool {
        self.facts(fid)
            .params
            .as_ref()
            .is_some_and(|info| info.stub_only)
    }
    pub fn expr(&self, id: ExprId) -> &IrExpr {
        &self.exprs[id as usize]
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
    pub fn construction_target(
        &self,
        construction: ExprId,
    ) -> Option<crate::ir::IrConstructorTarget> {
        self.construction_targets.get(&construction).copied()
    }

    pub fn add_expr(&mut self, mut e: IrExpr) -> ExprId {
        let id = self.exprs.len() as u32;
        match &mut e {
            IrExpr::PropertyRead { operation, .. } | IrExpr::PropertyWrite { operation, .. } => {
                operation.get_or_insert(id);
            }
            _ => {}
        }
        self.exprs.push(e);
        id
    }
    /// The declaration facts of function `function`.
    pub fn facts(&self, function: FunId) -> &FunctionFacts {
        self.function_facts.get(function)
    }
    pub fn facts_mut(&mut self, function: FunId) -> &mut FunctionFacts {
        self.function_facts.get_mut(function)
    }
    /// Every function with its exact source declaration name, in declaration order.
    pub fn source_named_functions(&self) -> impl Iterator<Item = (FunId, &String)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.source_name.as_ref()?)))
    }
    /// Every function whose declared types spell a `typealias`, in declaration order.
    pub fn declared_spelling_functions(
        &self,
    ) -> impl Iterator<Item = (FunId, &crate::spelling::DeclaredSpellings)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.declared_spellings.as_ref()?)))
    }
    pub fn add_fun(&mut self, f: IrFunction) -> FunId {
        let id = self.functions.len() as u32;
        self.functions.push(f);
        id
    }
    pub fn add_class(&mut self, c: IrClass) -> ClassId {
        let id = self.classes.len() as u32;
        self.classes.push(c);
        id
    }
}

mod class_declaration_facts;
pub use class_declaration_facts::IrDeclarationlessVisibility;
mod class_skeletons;
mod data_class_members;
mod debug_lines;
pub use debug_lines::IrExternalFrameLine;
mod debug_locals;
mod external_builtin_implementations;
mod external_overrides;
mod generated_members;
pub use data_class_members::IrDataClassMemberRole;
pub(crate) use debug_lines::UnitBodyExit;
pub use debug_locals::{IrCatchBinding, IrCatchName, IrLambdaForm, IrLambdaOrigin};
pub use debug_locals::{IrDebugLocalProvenance, IrInlineLocalRole};
pub use generated_members::{
    IrGeneratedClassRole, IrGeneratedFunctionRole, IrMemberPlacement, IrValueClassAnyMember,
};
pub use generated_members::{
    IrGeneratedDeclarationDebug, IrGeneratedFunctionMetadata, IrGeneratedFunctionMetadataScope,
    IrGeneratedFunctionPublication, IrGeneratedMemberPublication,
};
mod checked_operation;
pub use checked_operation::{IrAtomicFieldStorage, IrCheckedOperation};
mod construction_entries;
mod exported_entries;
pub use exported_entries::RuntimeBinding;
mod function_parameters;
mod value_class_constructions;
pub use function_parameters::*;
mod traversal;
pub use traversal::*;
pub mod clone;
#[cfg(test)]
pub(crate) use clone::make_expression_children_unique;
pub use clone::make_expression_children_unique_tracked;
pub(crate) use clone::{
    clone_body_into_declaration, clone_class_method, clone_expression_dag_reusing,
    clone_expression_with_own_lambdas, clone_function_implementation, clone_initializer_into,
    relocate_with_operands, remap_direct_children, InitializerDestination,
};
pub use clone::{clone_expression_dag, clone_expression_dags};
mod semantic_validation;
pub use semantic_validation::{
    IncompleteIrFact, InvalidIrContract, NullableSamContractViolation, UndeterminedIrType,
};
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
