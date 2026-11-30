//! Library metadata shared by symbol sources.

mod annotation_application;
mod annotation_argument_provenance;
mod array_factories;
pub(crate) mod builtin_declaration;
pub mod builtin_member_realization;
pub(crate) mod builtin_top_level_realization;
mod call_arg_mapping_failure;
mod call_realization;
mod call_sig;
mod callable_scope_rung;
mod class_identity;
mod class_name_property;
mod classifier_application;
mod classifier_callables;
mod classifier_declaration;
mod classifier_kind;
mod classifier_role;
mod compiler_intrinsic;
mod core_builtins;
mod core_identities;
mod declaration_header;
mod declared_members;
mod declared_result_alias;
mod default_value;
mod dependency_access_policy;
mod dependency_body_contract;
mod dependency_body_modifiers;
pub mod function_classifiers;
mod generic_signature;
mod inline_body;
mod inline_kind;
pub(crate) mod intrinsic_const_numeric;
mod klib_body_accessor;
mod klib_body_class;
mod linear_memory;
mod member_flags;
mod member_records;
mod metadata_normalization;
mod param_flags;
pub mod physical_parameter_plan;
mod platform_abi;
mod platform_contract;
mod property_accessor_role;
mod property_producer;
mod provider_override;
mod result_nullability;
mod runtime_exception;
mod sam_application;
mod scalar_instruction;
mod singleton_dispatch;
mod source_inputs;
mod stdlib_klib_intrinsics;
pub use annotation_application::{
    AnnotationApplication, AnnotationElementDefault, AnnotationParameterPolicy,
    AnnotationPositionalPolicy,
};
pub use annotation_argument_provenance::AnnotationArgumentProvenance;
pub use call_arg_mapping_failure::{CallArgMappingError, CallArgMappingFailure};
pub(crate) use call_realization::KlibBodyCallableShape;
pub use call_realization::KlibBodyCompanionReceiver;
pub use call_realization::{
    CFunctionAbi, DefaultCallRealization, DirectCFunction, ExternalCallableKind,
    ExternalCallableRealization, ExternalPropertyRealization, KlibBodyCallable,
    KlibDeclarationSignature, KlibDependencyCallable, NonvirtualCallRealization,
    OverriddenCallKind, OverriddenCallRealization,
};
pub use call_sig::{map_call_sig_args, required_arity};
pub use callable_scope_rung::CallableScopeRung;
pub use class_identity::KlibClassIdentity;
pub(crate) use classifier_application::{
    application_arguments_with_star_bounds, classifier_bindings, classifier_type_parameter_bounds,
    has_placeholder_star,
};
pub(crate) use classifier_callables::{
    constructor_declaration_signature, constructor_generic_signature, ConstructorAlias,
    ConstructorCallConstraints,
};
pub use classifier_callables::{BoundInnerConstructor, ConstructorCandidate, ConstructorOrigin};
pub(crate) use classifier_declaration::type_alias_target_classifier;
pub use classifier_declaration::{
    AliasExpansion, ClassifierDeclaration, ClassifierDeclarationKey, TypeAliasTemplate,
};
pub use classifier_kind::TypeKind;
pub use declaration_header::{
    DeclarationHeader, DeclarationLanguage, HeaderSignature, HeaderSupertype, HeaderTypeParameter,
};
pub use declared_members::{
    DeclaredConstructor, DeclaredFunction, DeclaredMembers, DeclaredParameter, DeclaredProperty,
    KotlinModality,
};
pub use declared_result_alias::DeclaredResultAlias;
pub use default_value::DefaultValue;
pub use dependency_access_policy::DependencyAccessPolicy;
pub use dependency_body_contract::DependencyBodyFacts;
pub(crate) use dependency_body_contract::{
    DependencyBodyProviderRole, DependencyBodyProviderSnapshot, DependencyBodySnapshot,
};
pub(crate) use dependency_body_modifiers::KlibBodyDeclarationModifiers;
pub use inline_kind::InlineKind;
pub use klib_body_accessor::DependencyGetterSignature;
pub(crate) use klib_body_accessor::{KlibAccessorRole, KlibBodyAccessor};
pub use krusty_core::enhanced_nullability::{EnhancedResult, TypeEnhancement};
pub use param_flags::ParamFlags;
pub use physical_parameter_plan::PhysicalParameterSlot;
pub use platform_abi::PlatformAbi;
pub use platform_contract::{
    PlatformInitializationError, PlatformSourceHeaderInput, SourceHeaderError,
};
pub use property_accessor_role::{PropertyAccessorCandidate, PropertyAccessorRole};
pub use property_producer::PropertyProducer;
pub use provider_override::ProviderOverrideSlot;
pub use result_nullability::{ResultEnhancement, ReturnInfo};
pub use runtime_exception::{RuntimeExceptionKind, RuntimeExceptionLayout};
pub(crate) use sam_application::{sam_application_bindings, sam_substitute};
pub use singleton_dispatch::SingletonDispatch;
pub(crate) use source_inputs::{ReceiverInputBounds, SourceInputDeclaration};
pub(crate) use stdlib_klib_intrinsics::{stdlib_klib_intrinsic, StdlibKlibIntrinsic};

use crate::fx_hash::{HashMap, HashSet};
use crate::types::InlineParameterModifier;
pub use crate::types::Visibility;
use crate::types::{SemanticCallRole, SemanticCallableOwner, Ty, TyKind, TypeName, TypeNameList};
pub(crate) use array_factories::kotlin_array_factory_kind;
pub(crate) use class_name_property::{realize_class_is_instance, realize_class_name_property};
pub use compiler_intrinsic::{
    AdjacentDirection, AtomicOperation, CharArrayRange, ClassNameKind, CompilerIntrinsic,
    IndicesReceiver, ListStorageConstruction, ResultFailureIntrinsic, SurrogateHalf,
    ZeroDivisorCheck,
};
pub(crate) use core_builtins::add_core_builtin_declarations;
pub use generic_signature::{GenericReturnPolicy, GenericSig};
pub use inline_body::{
    InlineBodyCall, InlineBodyCallReceiver, InlineBodyDefault, InlineBodyFrame, InlineBodyPlan,
    InlineBodyRecovery, InlineBodySource, InlineBodyValue, InlineCollectionAppend,
    InlineCollectionCapacity, InlineCollectionLocalNames, InlineIterationIndex,
    InlineIterationTraversal,
};
#[cfg(test)]
pub(crate) use klib_body_class::test_fixture as klib_body_class_fixture;
pub(crate) use klib_body_class::{
    KlibBodyClassContract, KlibBodyClassParameters, KlibClassStorage, KlibStoredField,
};
pub use linear_memory::LinearMemoryOperation;
pub use member_flags::LmFlags;
pub(crate) use metadata_normalization::{
    associated_function_parameter_identities, associated_property_parameter_identities,
    classifier_shape, constructor_parameter_identities, constructor_parameter_list,
    declared_constructor, declared_formal_types, declared_function, declared_nested_type_alias,
    declared_property, declared_retention, declared_targets, declared_type_alias,
    enum_entries_getter, enum_value_of, enum_values, function_generic_sig,
    function_parameter_identities, member_record, metadata_declaration_name,
    only_input_type_formals, property_parameter_identities, reified_type_parameter_ordinals,
    settle_no_arg_construction, CallablePlacement, ClassTypeParameters, EnclosingBounds,
    FunctionParameterIdentities, PropertyAccessorNames, PropertyParameterIdentities,
    TypeParameterIdentities,
};
pub use scalar_instruction::{ScalarClass, ScalarComparison, ScalarInstruction};
use std::borrow::Cow;

/// Declaration-level classifier access. Unlike [`Visibility`], this preserves JVM package-private
/// metadata; accessibility itself is computed by the resolver from this fact and its use context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassifierAccess {
    Public,
    Internal,
    Protected,
    Private,
    PackagePrivate,
}

/// Inheritance capabilities declared by one classifier. This is part of the classifier record, not a
/// second provider query; core consumes it while walking the class model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassifierInheritance {
    pub is_abstract: bool,
    pub is_extensible: bool,
    pub has_no_arg_constructor: bool,
}

impl Default for ClassifierInheritance {
    fn default() -> Self {
        Self {
            is_abstract: false,
            is_extensible: false,
            has_no_arg_constructor: true,
        }
    }
}

impl From<Visibility> for ClassifierAccess {
    fn from(visibility: Visibility) -> Self {
        match visibility {
            Visibility::Public => Self::Public,
            Visibility::Internal => Self::Internal,
            Visibility::Protected => Self::Protected,
            Visibility::Private => Self::Private,
            Visibility::PackagePrivate => Self::PackagePrivate,
        }
    }
}

impl ClassifierAccess {
    pub fn visibility(self) -> Visibility {
        match self {
            Self::Public => Visibility::Public,
            Self::Internal => Visibility::Internal,
            Self::Protected => Visibility::Protected,
            Self::Private | Self::PackagePrivate => Visibility::Private,
        }
    }
}

pub use crate::types::{TypeParameterBounds, TypeParameterView, TypeParameters, TypeVariance};

/// Provider-owned physical realization of a semantic member. Resolution carries this opaque handle
/// unchanged; only lowering interprets it after overload selection has committed the declaration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberRealization {
    /// Ordinary dispatch through the semantic receiver.
    #[default]
    Dispatch,
    /// Direct provider call. Some realizations encode the semantic receiver as their first argument
    /// (value-class implementation methods); others address a singleton implementation directly.
    Direct { pass_receiver: bool },
    /// Compiler-supplied implementation attached to this exact semantic declaration. The provider
    /// identifies the declaration; common lowering only preserves the operation for each backend.
    Intrinsic(CompilerIntrinsic),
    /// A builtin range operator whose declaration is semantic but whose platform implementation is
    /// not an instance method on the receiver. The selected provider supplies the construction plan;
    /// lowering never infers this from a callable name.
    RangeConstruction { open_end: bool },
}

/// Neutral result required by the JVM's type-safe collection protocol for one exact declaration.
/// A JVM declaration provider assigns this role while the decoded Kotlin builtin identity and its
/// physical realization are still together; later phases carry it without recognizing a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionBarrierOutcome {
    False,
    NotFound,
    Null,
}

/// The JVM type-safe collection protocol of one exact declaration: the parameters a call through
/// the erased declaration checks against the override's types, in declaration order, and the
/// neutral result when one of them is not. `MutableMap.remove(key, value)` checks both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionBarrier {
    pub checked_parameters: &'static [u16],
    pub outcome: CollectionBarrierOutcome,
}

/// One member (constructor, member function/property accessor, or companion member) of a library
/// type, in Kotlin terms. `descriptor` is an opaque backend token (a JVM method descriptor) the
/// matching emitter consumes verbatim — the front end matches on `params`/`ret`, never parsing it.
#[derive(Clone, Debug)]
pub struct LibraryMember {
    /// Stable provider identity copied from the normalized callable candidate after selection.
    pub external_identity: Option<crate::fir::ExternalCallableId>,
    /// Qualified source namespace that declares this callable, preserved independently of its
    /// physical owner. Backends consume the latter; semantic hierarchy queries consume this.
    pub declaration_owner: Option<crate::types::SemanticCallableOwner>,
    /// Stable dependency declaration that supplies inherited default expressions for this selected
    /// override. The selected callable remains [`Self::external_identity`]; a target consumes this
    /// second opaque identity only when the checked call omits an argument.
    pub external_default_provider: Option<crate::fir::ExternalCallableId>,
    /// Semantic property owning this member when it is being used as an accessor.
    pub external_property_identity: Option<crate::fir::ExternalPropertyId>,
    /// Exact language-level role retained from the selected declaration. Providers assign this at
    /// their boundary; checked FIR carries it without re-identifying the member from its spelling.
    pub semantic_role: Option<SemanticCallRole>,
    /// See [`LibraryCallable::overridden_declarations`].
    pub overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    /// Exact singleton instance that dispatches this selected object member. This is a semantic
    /// call-shape fact: checked FIR materializes the value as its dispatch receiver, while lowering
    /// only consumes that receiver and the already-selected callable identity.
    pub singleton_dispatch: Option<Box<SingletonDispatch>>,
    /// The Kotlin/source name used for resolution (`CharSequence.get`, `Number.toInt`).
    pub name: String,
    /// Concrete platform owner when it differs from the receiver's resolved type.
    pub owner: Option<TypeName>,
    /// Physical method name when it differs from the Kotlin/source member name.
    pub physical_name: Option<String>,
    /// Declaration/ABI parameter types before call-site generic substitution. Resolution specializes
    /// [`Self::params`]; lowering consumes this stable parallel shape.
    pub physical_params: Vec<Ty>,
    /// Named slots of [`Self::physical_params`]. A missing plan is not a source-parameter vector.
    pub physical_parameter_plan: Option<Box<[PhysicalParameterSlot]>>,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub physical_ret: Ty,
    pub descriptor: String,
    pub realization: MemberRealization,
    pub signature: Option<String>,
    /// The member's PARSED generic signature, if the provider has one — carries type-variable binding
    /// facts (a constructor's `(TA;TB;)V`) without making consumers parse backend signature strings.
    /// Used to infer a construction's type arguments against the enclosing type's [`LibraryType::type_params`].
    pub generic_sig: Option<GenericSig>,
    /// Pre-substitution source parameters: contexts, extension receiver, then values, as in
    /// [`LibraryCallable::declared_params`]. Runtime outer/default ABI slots are excluded.
    pub declared_params: Option<Box<[Ty]>>,
    /// The declaration returns through a projected generic position whose erased top result must
    /// not be treated as an ordinary inferred `Any`. This semantic applicability fact is retained
    /// on the selected member so Pass 2 never reopens the signature graph to rediscover it.
    pub projected_return_hazard: bool,
    /// Bit-packed `ret_nullable`/`is_interface`/`suspend` (read via the accessors below; set via `set_*`).
    /// `ret_nullable` — Kotlin metadata return nullability (`T?`); descriptors erase this, but resolution
    /// needs it so nullable generic/member returns stay boxed/reference-like until a use site demands
    /// unboxing. `suspend` — the member is a `suspend fun`; a call site inside a suspend body must thread
    /// a `Continuation` into the emitted invoke (its CPS descriptor rebuilt by the coroutine pass) and
    /// treat the Object-erased result as `ret`.
    pub flags: LmFlags,
    pub inline: InlineKind,
    /// At least one member type parameter carries Kotlin's `reified` modifier.
    pub reified: bool,
    /// Structural expansion decoded from this exact member's inline body.
    pub inline_body_plan: Option<Box<InlineBodyPlan>>,
    /// The member's Kotlin visibility, from its bytecode access flags/`@Metadata`. A `Protected` member
    /// is surfaced (not dropped) so a subclass can reach an inherited classpath member. A call in
    /// that subclass's own method is an ordinary invoke; a nested class in another package reaches
    /// it through the subclass's `access$` bridge. `Public` by default.
    pub visibility: Visibility,
    /// Source call-shape (parameter names + default flags + `required`, lambda parameter types) — the same
    /// facts `CallSig` carries for functions. Lets a resolver member query drive a NAMED-argument member
    /// call and lambda-parameter typing without the removed receiver-indexed `functions()` seam. Default
    /// (empty) for a provider that records no source parameter metadata.
    pub call_sig: CallSig,
    /// Leading context-parameter count of this member's logical parameter list.
    pub context_count: usize,
    /// Annotation class identities declared on this member. Consumers decide which annotations affect
    /// resolution/emission; the library layer only records their qualified identities.
    pub annotations: Vec<crate::types::TypeName>,
    /// See [`LibraryCallable::annotation_applications`].
    pub annotation_applications: Vec<crate::types::ResolvedAnnotation>,
    /// See [`LibraryCallable::deprecation`].
    pub deprecation: Option<std::sync::Arc<crate::types::DeprecatedDeclaration>>,
    /// Declared contract effects from metadata.
    pub contract: Option<std::sync::Arc<crate::contracts::Contract>>,
    /// Compiler-known strict-equality refinement for the `equals(Any?)` parameter.
    pub equality_bound: Option<Ty>,
    /// The Kotlin declaration's recorded return-value status; `None` for a declaration without
    /// Kotlin metadata (a Java member), which records none of its own.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
    /// File-independent values for source defaults, parallel to [`Self::params`]. Presence and named
    /// argument mapping remain in [`Self::call_sig`]; this payload is consumed only after selection.
    pub default_values: Vec<Option<DefaultValue>>,
    /// Opaque default-argument bridge coupled to this selected declaration.
    pub default_realization: Option<Box<DefaultCallRealization>>,
    /// Exact nonvirtual target when the declaration's own entry point is not callable directly: a
    /// constructor behind a public marker accessor, or a `super` call to a legacy interface body
    /// that lives on a receiver-first static holder. Ordinary calls still dispatch as declared.
    pub nonvirtual_realization: Option<Box<NonvirtualCallRealization>>,
    /// The member's DECLARED (un-erased, pre-substitution) return type, straight from `@Metadata` —
    /// the return analogue of [`LibraryCallable::source_receiver`], and recorded with no value-class
    /// reasoning of its own.
    ///
    /// [`Self::ret`] cannot serve: it is the SUBSTITUTED type, so `List<TokenBox>.get` and
    /// `A.create(): A<String>` both present as "returns a value class, physically `Object`" even though
    /// the first hands back a BOX out of a generic slot and the second the erased carrier. Only the
    /// DECLARATION separates them — `get` declares the type parameter `E`, `create` declares `A`. The
    /// value-class pass reads this to decide the result's representation. `None` when the provider
    /// records no metadata return classifier.
    pub declared_ret: Option<Ty>,
    /// See [`LibraryCallable::result_alias`].
    pub result_alias: Option<DeclaredResultAlias>,
    /// See [`LibraryCallable::overridden_results`].
    pub overridden_results: Box<[Ty]>,
    /// See [`LibraryCallable::enhanced_result`].
    pub enhanced_result: EnhancedResult,
    /// Language-defined classifier callable synthesized for this declaration (`None` for an ordinary
    /// one): a semantic identity, each backend deciding how the selected operation is realized.
    pub implicit_classifier_callable: Option<ImplicitClassifierCallable>,
    /// A compiled `companion { … }` block member's classifier; see `FunctionInfo`'s field.
    pub associated_classifier: Option<TypeName>,
    /// Classifier whose lexical body owns access to a private companion-block declaration.
    pub associated_access_owner: Option<TypeName>,
    /// Compiler-plugin expression implementation attached to this exact declaration. Ordinary
    /// declarations leave it unset; selection carries it unchanged to the plugin planning phase.
    pub plugin_expression: Option<PluginExpressionDeclaration>,
    /// Stable declaration identity for a member from the current compilation. Dependency and
    /// synthesized members leave this unset. Checked FIR retains this identity after the transient
    /// AST and resolver candidate are gone.
    pub stable_declaration: Option<crate::fir::DeclarationId>,
    /// Exact AST-backed member declaration selected from the current compilation. This is a handoff
    /// from selection to lowering, not an overload key. Dependency and synthesized members leave it
    /// unset.
    pub source_member: Option<SourceMember>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceMember {
    Class {
        file: u32,
        owner: u32,
        method: u32,
    },
    EnumEntry {
        file: u32,
        owner: u32,
        entry: u32,
        method: u32,
    },
    ClassProperty {
        file: u32,
        owner: u32,
        property: u32,
    },
}

impl SourceMember {
    pub fn file(self) -> u32 {
        match self {
            Self::Class { file, .. }
            | Self::EnumEntry { file, .. }
            | Self::ClassProperty { file, .. } => file,
        }
    }
}

/// Callable declarations contributed by the Kotlin language to a classifier rather than written in
/// its body. They participate in the ordinary classifier-callable overload set; the tag survives
/// selection so lowering never rediscovers the operation from its source name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImplicitClassifierCallable {
    EnumValues,
    EnumValueOf,
}

/// A property contributed by the Kotlin language to a classifier rather than declared on an
/// instance or companion object. Its source type is backend-neutral; a provider may additionally
/// attach the exact physical getter used by lowering.
#[derive(Clone, Debug)]
pub struct ClassifierProperty {
    pub operation: ImplicitClassifierProperty,
    pub ty: Ty,
    pub getter: Option<LibraryMember>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImplicitClassifierProperty {
    EnumEntries,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveBinaryIntrinsic {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveUnaryIntrinsic {
    Identity,
    Negate,
}

/// Opaque compiler-plugin implementation identity attached to one declared callable.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct PluginExpressionDeclaration {
    pub plugin: &'static str,
    pub operation: &'static str,
}

pub trait SemanticPlatform: crate::symbol_source::SymbolSource {
    fn klib_dependency_body_facts(&self) -> Option<DependencyBodyFacts<'_>> {
        None
    }

    /// Provider-owned policy for exact friend-module access to compiled declarations.
    fn dependency_access_policy(&self) -> &dyn DependencyAccessPolicy {
        dependency_access_policy::closed_dependency_access()
    }

    /// Confirm that every selected dependency was ingested completely before declaration lookup.
    fn validate_initialization(&self) -> Result<(), PlatformInitializationError> {
        Ok(())
    }

    /// Install declaration headers contributed by platform source languages before Kotlin
    /// signature resolution starts. `source_classifiers` is the stable, qualified Kotlin
    /// classifier inventory already extracted in Pass 1, with each classifier's declared
    /// visibility; it lets a Java provider resolve a header such as `class J extends K` even though
    /// `K.class` has not been emitted yet, and decide which of `K`'s nested classifiers `J`
    /// inherits.
    ///
    /// Implementations may retain normalized declaration records for the lifetime of this
    /// compilation, but must not retain source text, source ranges as lookup keys, or executable
    /// bodies. The default accepts an all-Kotlin source set and rejects the first foreign input.
    fn install_source_module_headers(
        &self,
        sources: &[PlatformSourceHeaderInput<'_>],
        _source_classifiers: &[(TypeName, crate::types::Visibility)],
    ) -> Result<(), SourceHeaderError> {
        match sources.first() {
            Some(source) => Err(SourceHeaderError {
                source: source.source,
                message: "the selected platform does not provide Java source headers".into(),
            }),
            None => Ok(()),
        }
    }

    /// The declaration of a library classifier as its source language states it, for a consumer
    /// that shows declarations. `None` for a classifier this provider does not declare.
    fn declaration_header(&self, _classifier: TypeName) -> Option<DeclarationHeader> {
        None
    }

    /// The members a library classifier declares, as its source language states them, beside its
    /// [`Self::declaration_header`]. `None` for a classifier this provider does not declare, or
    /// whose members it does not read yet.
    fn declared_members(&self, _classifier: TypeName) -> Option<DeclaredMembers> {
        None
    }

    /// The names this platform gives declarations in its binary interface, if it has one.
    fn abi(&self) -> Option<&dyn PlatformAbi> {
        None
    }

    /// The platform class the classifier is mapped to, as kotlinc's class map gives it.
    fn platform_class(&self, _classifier: TypeName) -> Option<TypeName> {
        None
    }

    /// The classifier the platform class is read as, as kotlinc's class map gives it.
    fn mapped_classifier(&self, _class: TypeName) -> Option<TypeName> {
        None
    }

    /// Whether this classifier is an `expect annotation class` with no declaration on the current
    /// target. It is visible in common sources and erased when that target supplies no `actual`.
    fn is_optional_expectation(&self, _classifier: TypeName) -> bool {
        false
    }

    /// Semantic interface/class used by the platform libraries to model a function value of `arity`.
    fn function_type(&self, _arity: usize) -> Option<Ty> {
        None
    }

    /// The value-class underlying type for a semantic type, when this source knows it. The default has
    /// no value classes; a library provider recovers the underlying from its type metadata plus
    /// any builtins whose source type is not represented as `Ty::Obj` (`UInt` → `Int`).
    fn value_underlying(&self, _ty: Ty) -> Option<Ty> {
        None
    }

    /// Whether this classifier's classifier callables are inherited by its subtypes, so that
    /// classifier-qualified and lexical lookup continue through its semantic supertype chain.
    /// Foreign-language providers use this for declarations whose source language permits
    /// inherited static members (a Java class, not a Java interface); ordinary Kotlin classifiers
    /// keep the default closed scope.
    fn inherits_classifier_callables(&self, _internal: TypeName) -> bool {
        false
    }

    /// A receiver-less property contributed to a package namespace. Providers normalize any
    /// target-specific storage into an ordinary property before returning it.
    fn top_level_associated_property(
        &self,
        _package: TypeName,
        _name: &str,
    ) -> Option<PropertyInfo> {
        None
    }

    /// Provider-owned source diagnostic label for an already-selected external property accessor.
    /// This is presentation provenance only: it must not participate in lookup, applicability, FIR,
    /// lowering, or target realization. A foreign provider may use it to preserve that language's
    /// declaration spelling (for example Java's `static field p: Int`) in an access diagnostic.
    fn external_property_diagnostic_label(
        &self,
        _property: crate::fir::ExternalPropertyId,
        _name: &str,
        _ty: Ty,
    ) -> Option<String> {
        None
    }

    /// The name this platform answers to in a source-set diagnostic — the token the reference
    /// compiler writes in `expected <name> has no actual declaration in module <m> for <target>`.
    ///
    /// A platform names ITSELF. The common frontend has no way to know which target it is
    /// compiling for, and a constant there is one target's name written into code that is
    /// supposed to be target-neutral: it would still say `for JVM` under a JS backend. `None`
    /// means this provider takes no part in source-set diagnostics, and a check that needs the
    /// name reports an internal error rather than inventing one.
    fn diagnostic_target_name(&self) -> Option<&str> {
        None
    }

    /// The error this platform reports for a value of type `Array<Nothing?>`, which it cannot
    /// represent. `None` where such an array is an ordinary value.
    fn array_of_nullable_nothing_error(&self) -> Option<&'static str> {
        None
    }

    /// Whether a suspension point inside a `synchronized` or `withLock` block is an error on this
    /// platform: the JVM releases a monitor only on the thread that acquired it.
    fn rejects_suspension_in_critical_sections(&self) -> bool {
        false
    }

    /// Normalize a semantic type to the identity used when comparing source call arguments against
    /// compiled-library signatures. This is not an emit descriptor; it is a semantic compatibility key.
    /// Implementations that do not need library-name normalization return the type unchanged.
    fn library_value_form(&self, ty: Ty) -> Ty {
        ty
    }

    fn library_value_form_name(&self, internal: TypeName) -> TypeName {
        self.library_value_form(Ty::obj_name(internal))
            .obj_internal()
            .unwrap_or(internal)
    }

    /// Whether two results satisfy covariance in the provider's override model. Common checking
    /// asks this only after ordinary semantic subtyping fails for declarations that already share
    /// a provider override slot. The provider must compare the result carriers themselves; an input
    /// key alone is never sufficient evidence for result compatibility.
    fn provider_override_result_refines(
        &self,
        _source: &dyn crate::symbol_source::SymbolSource,
        _implementation: Ty,
        _declaration: Ty,
    ) -> bool {
        false
    }

    /// Convert a platform classifier name to the identity used by source resolution.
    fn canonical_source_type_name(&self, internal: TypeName) -> TypeName {
        internal
    }

    /// A classpath `typealias`'s EXPANSION. `typealias Lens<S, A> = PLens<S, S, A, A>` maps two
    /// arguments onto four positions, so a use site must substitute rather than paste its arguments
    /// onto the target. `None` when the identity is not a published alias declaration.
    fn type_alias_expansion(&self, _internal: TypeName) -> Option<AliasExpansion> {
        None
    }

    /// Whether a library owner belongs to the platform's default Kotlin library surface.
    fn is_default_library_owner(&self, _internal: TypeName) -> bool {
        false
    }

    /// Whether a resolved top-level callable is the platform's erased contract-declaration
    /// intrinsic. Consumers ask after ordinary import-scoped symbol resolution, so source/module
    /// shadowing and aliases are handled once by the resolver; the provider owns the physical
    /// callable identity and no facade/class name leaks into target-neutral checking code.
    fn is_erased_contract_callable(&self, _callable: &LibraryCallable) -> bool {
        false
    }

    /// The Kotlin package that declares library top-level callable `callable`, whose `owner` may
    /// be the platform container realizing it rather than the package itself.
    fn top_level_callable_package(&self, callable: &LibraryCallable) -> TypeName {
        callable.owner
    }

    /// The contract-DSL member the selected declaration `callable` is, by its complete signature:
    /// a description's call means an effect only when it selected one of these declarations.
    fn contract_dsl_member(
        &self,
        _callable: &crate::contracts::SelectedDslCallable<'_>,
    ) -> Option<crate::contracts::DslMember> {
        None
    }

    /// Primitive represented by a platform wrapper type.
    fn boxed_primitive(&self, _ty: Ty) -> Option<Ty> {
        None
    }

    /// Primitive represented by a nullable source value or a platform wrapper reference. This is the
    /// single semantic query for checker/lowerer sites that accept either representation; centralizing the
    /// composition prevents equality, coercion, and emission from growing separate target-specific tests.
    fn reference_primitive(&self, ty: Ty) -> Option<Ty> {
        ty.nullable_primitive().or_else(|| self.boxed_primitive(ty))
    }

    /// If values of this type can be invoked like a Kotlin function, return their arity. Plain
    /// `Ty::Fun` is handled by the default; platform providers can add callable runtime types such as
    /// property references without the checker knowing their class names.
    fn function_like_arity(&self, ty: Ty) -> Option<usize> {
        ty.fun_arity().map(usize::from)
    }

    /// The platform/library type used for a property reference with the given arity and mutability.
    /// Resolver needs this type so direct property-reference APIs (`get`, `name`) keep working, but the
    /// actual class name is provider-owned.
    /// `args` are the reference type's own type arguments in declaration order — `[V]` for a
    /// `KProperty0<V>`, `[Recv, V]` for a `KProperty1<Recv, V>`. Passing them is what makes
    /// `(::foo).get()` type as the property's own type instead of the erased upper bound.
    fn property_reference_type(&self, _arity: usize, _mutable: bool, _args: &[Ty]) -> Option<Ty> {
        None
    }

    /// Platform reflection classifier for an already-resolved callable-reference signature.
    /// Direction matters: the signature selects the classifier; consumers never parse a classifier
    /// name to reconstruct the signature.
    fn function_reference_type(&self, _function: Ty) -> Option<Ty> {
        None
    }

    /// The type produced by a class literal (`X::class`) on this target/platform.
    fn class_literal_type(&self) -> Option<Ty> {
        None
    }

    /// A platform property implemented by compiler lowering rather than an ordinary getter.
    fn intrinsic_property(&self, _receiver: Ty, _name: &str) -> Option<LibraryMember> {
        None
    }

    /// Platform constraints not represented in the ordinary semantic hierarchy.
    fn implicit_common_supertypes(&self, _types: &[Ty]) -> Vec<SemanticSupertype> {
        Vec::new()
    }

    /// Additional default wildcard-import packages contributed by this platform, in dotted Kotlin
    /// package syntax. Common Kotlin defaults live in the resolver; this hook is only for documented
    /// target additions such as JVM's `java.lang` and `kotlin.jvm`.
    fn platform_default_import_packages(&self) -> &'static [&'static str] {
        &[]
    }

    /// Project accessor methods inherited through a foreign classifier into semantic Kotlin
    /// properties. Core supplies the federated declaration source so a provider can pair methods
    /// across module/library boundaries; the provider derives each property from the methods the
    /// hierarchy declares, and the returned values are ordinary [`PropertyInfo`] records.
    /// Targets without accessor-property interop return an empty set.
    fn inherited_accessor_properties(
        &self,
        _source: &dyn crate::symbol_source::SymbolSource,
        _receiver: Ty,
        _property: &str,
    ) -> PropertySet {
        PropertySet::default()
    }

    /// Resolve a built-in type's SIMPLE name (`List`, `Map`, `Comparable`) to its front-end internal
    /// name, when the local type-reference resolver has no classpath/import context. The source owns
    /// this because built-in identity may come from compiled library metadata.
    /// `None` for a name that is not a platform/library built-in.
    fn builtin_type_internal(&self, _simple_name: &str) -> Option<String> {
        None
    }

    /// The reified type-parameter formal NAMES a compiled generic signature declares, in order. The
    /// source parses its own metadata/signature format; consumers bind names without parsing backend text.
    fn signature_formal_names(&self, _signature: &str) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SemanticSupertype {
    pub name: TypeName,
    pub type_parameters: usize,
}

impl LibraryMember {
    /// The accessor a backend emits for the synthetic `entries` property of an enum declared in
    /// the module being compiled. It has no source declaration, so it is described here once, in
    /// the same [`LibraryMember`] capability a dependency provider publishes, and every consumer
    /// reads that one target rather than reconstructing the call. The logical name stays
    /// uncallable: `Enum.getEntries()` is not a Kotlin source function; only the synthetic
    /// `Enum.entries` property may select its physical name.
    pub fn source_enum_entries_accessor(owner: TypeName) -> Self {
        let mut entries = LibraryMember::new(
            "<enum-entries-accessor>".to_string(),
            Vec::new(),
            Ty::obj_args("kotlin/enums/EnumEntries", &[Ty::obj_name(owner)]),
            "()Lkotlin/enums/EnumEntries;".to_string(),
        );
        entries.owner = Some(owner);
        entries.physical_name = Some("getEntries".to_string());
        entries
    }

    pub fn new(name: String, params: Vec<Ty>, ret: Ty, descriptor: String) -> Self {
        let call_sig = CallSig::metadata_plain(params.len());
        let parameter_plan = physical_parameter_plan::source_parameter_plan(params.len());
        LibraryMember {
            deprecation: None,
            external_identity: None,
            declaration_owner: None,
            external_default_provider: None,
            external_property_identity: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            singleton_dispatch: None,
            name,
            owner: None,
            physical_name: None,
            physical_params: params.clone(),
            physical_parameter_plan: Some(parameter_plan),
            params,
            ret,
            physical_ret: ret,
            descriptor,
            realization: MemberRealization::Dispatch,
            signature: None,
            generic_sig: None,
            projected_return_hazard: false,
            declared_params: None,
            flags: LmFlags::default(),
            inline: InlineKind::None,
            reified: false,
            inline_body_plan: None,
            visibility: Visibility::Public,
            call_sig,
            context_count: 0,
            annotations: Vec::new(),
            annotation_applications: Vec::new(),
            contract: None,
            equality_bound: None,
            return_value_status: None,
            default_values: Vec::new(),
            default_realization: None,
            nonvirtual_realization: None,
            declared_ret: None,
            result_alias: None,
            overridden_results: Box::new([]),
            enhanced_result: EnhancedResult::NONE,
            implicit_classifier_callable: None,
            associated_classifier: None,
            associated_access_owner: None,
            plugin_expression: None,
            stable_declaration: None,
            source_member: None,
        }
    }

    /// The semantic extension receiver published by this declaration. Generic signatures retain
    /// the declaration-owned receiver; non-generic members carry it in the logical parameter list
    /// after the context prefix. Physical parameters and descriptors are deliberately irrelevant.
    pub fn semantic_extension_receiver(&self) -> Option<Ty> {
        if !self.is_member_extension() {
            return None;
        }
        self.generic_sig
            .as_ref()
            .and_then(|signature| signature.receiver)
            .or_else(|| self.params.get(self.context_count).copied())
    }
    pub fn owner_name(&self) -> Option<String> {
        self.owner.map(TypeName::render)
    }
}

/// Which source a resolved callable came from — set by the source that resolves it, read by the
/// lowerer to choose the emit form: a current-module callable lowers to a same-file `Local`/cross-file
/// call, a library callable to an `invokestatic`/external call. `facade` is the module callable's
/// declaring facade internal name (the file/class it belongs to). Defaults to [`Origin::Library`].
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Origin {
    #[default]
    Library,
    Module {
        facade: TypeName,
    },
}

/// A package-level callable: a top-level function (`listOf`), or an extension (its receiver is the
/// first parameter). `owner` is the internal name of the facade/declaring container for emit.
#[derive(Clone, Debug)]
pub struct LibraryCallable {
    /// Stable provider-owned declaration identity. Current-module declarations use FIR's
    /// [`crate::fir::CallableId`] instead; a dependency provider assigns this once and keeps the
    /// target-specific realization in its backend-owned table.
    pub external_identity: Option<crate::fir::ExternalCallableId>,
    /// Stable dependency declaration supplying defaults inherited by this selected override. This
    /// never participates in lookup or selection; it is retained only for target realization after
    /// checked arguments identify omitted parameter slots.
    pub external_default_provider: Option<crate::fir::ExternalCallableId>,
    /// Semantic property declaration owning this accessor, when this callable was exposed through
    /// a Kotlin property. Explicit calls still use `external_identity`; property reads/writes carry
    /// this distinct identity so the target backend alone chooses field versus accessor realization.
    pub external_property_identity: Option<crate::fir::ExternalPropertyId>,
    /// Exact semantic namespace that declares this callable. This is provider-owned identity, not
    /// the physical JVM facade/class in [`Self::owner`]. Keeping it on the normalized declaration
    /// lets cached inline-body dependencies be re-interned in another classpath without recovering
    /// semantics from their physical target spelling.
    pub declaration_owner: Option<SemanticCallableOwner>,
    pub owner: TypeName,
    /// Kotlin/source name used for selection.
    pub name: String,
    /// Target method/field spelling when it differs from [`Self::name`]. Backends consume this only
    /// after semantic selection has fixed the callable identity.
    pub physical_name: Option<String>,
    /// Kotlin declaration name used by callable reflection when the physical platform method has a
    /// different spelling (for example a value-class-mangled JVM method). This is provider-
    /// normalized declaration data, never a call-site spelling.
    pub reflection_name: Option<String>,
    /// Compiler implementation attached to this exact declaration, if it has no ordinary callable
    /// body on the target. Selection remains completely ordinary; the backend consumes this tag only
    /// after the checker has committed the call target.
    pub compiler_intrinsic: Option<CompilerIntrinsic>,
    /// Exact language-level role of this declaration, when target realization needs more than its
    /// stable callable identity. Providers assign it at the declaration boundary.
    pub semantic_role: Option<SemanticCallRole>,
    /// The property accessor a Java method is, when it overrides an inherited Kotlin property's
    /// accessor. The Java provider derives the candidate properties from the method's platform
    /// spelling; the hierarchy confirms one with a Kotlin property declaration.
    pub property_accessor_role: Option<Box<PropertyAccessorRole>>,
    /// Exact identities of the declarations this callable overrides, as the core member hierarchy
    /// proved them while normalizing the selected family; empty for a declaration that overrides
    /// nothing or was not reached through a hierarchy walk.
    pub overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    /// JVM collection barrier role of this exact decoded builtin declaration.
    pub collection_barrier: Option<CollectionBarrier>,
    pub plugin_expression: Option<PluginExpressionDeclaration>,
    /// Structural expansion decoded from this exact declaration's inline body.
    pub inline_body_plan: Option<Box<InlineBodyPlan>>,
    /// Call-site-specialized source parameter types used for applicability and checking.
    pub params: Vec<Ty>,
    /// Declaration parameter types used by the platform ABI. Generic selection may specialize
    /// [`Self::params`], but it never changes this vector (`fun <T> id(x: T)` remains `Object`-erased
    /// when called as `id("x")`).
    pub physical_params: Vec<Ty>,
    /// Named slots of [`Self::physical_params`]. A missing plan is not a source-parameter vector.
    pub physical_parameter_plan: Option<Box<[PhysicalParameterSlot]>>,
    /// The *logical* return type — for a generic callable, the substituted type (`listOf<Int>` →
    /// `List<Int>`, `first()` → the element). The checker reports this.
    pub ret: Ty,
    /// The *physical* (erased) return type the JVM signature actually produces (`Object` for an erased
    /// type parameter). The backend inserts the unbox/checkcast bridging `physical_ret` → `ret`.
    pub physical_ret: Ty,
    pub descriptor: String,
    /// The callee is a `suspend` fun/extension — a call to it inside a suspend body threads a
    /// `Continuation` (and a lambda whose body calls one becomes a coroutine state machine). The checker
    /// records this on the resolved callable so the lowerer never re-queries the library for it.
    pub suspend: bool,
    /// The semantic declaration has no implementation. This lives on the callable handle so
    /// property accessors and functions expose the same provider-normalized modality; physical JVM
    /// access flags are only one input at a provider boundary.
    pub is_abstract: bool,
    /// Declaration visibility copied from the member this callable was normalized from. `Public`
    /// when the constructor did not have a member. A protected member stays an ordinary invoke
    /// from the subclass itself; a nested class in another package reaches it through the
    /// subclass's `access$` bridge.
    pub visibility: Visibility,
    /// [`owner`](Self::owner) is an INTERFACE, so the call dispatches with `invokeinterface`. Carried on
    /// the selected callable because the owner's own declaration may not be re-readable at the call
    /// site: a mapped builtin's JVM owner (`java/util/List`) has no class file when no JDK is on the
    /// classpath, and the fact then exists only on the `.kotlin_builtins` member this callable was
    /// selected from. Dropping it emitted `invokevirtual` on an interface — an
    /// `IncompatibleClassChangeError` at class-load time.
    pub owner_is_interface: bool,
    /// A semantic member whose physical implementation is static and consumes the dispatch receiver
    /// as its leading argument. This remains an opaque realization fact; overload selection still
    /// treats the declaration as an ordinary member.
    pub member_realization: MemberRealization,
    /// The callee's inline-ness in one field (was `is_inline` + `must_inline`): [`InlineKind::CanInline`]
    /// for a Kotlin `inline` function the backend MAY splice instead of emitting an `invokestatic`,
    /// [`InlineKind::MustInline`] for a non-public `@InlineOnly` callee the backend MUST splice (no legal
    /// call site), [`InlineKind::None`] otherwise.
    pub inline: InlineKind,
    /// True when this resolves a `name$default` synthetic (a callable with defaulted parameters called
    /// with fewer arguments): `params` are the real parameters, and the backend appends zero/`null`
    /// placeholders for the omitted trailing ones, an `int` bit-mask (a bit set per omitted parameter),
    /// and a `null` marker — the JVM realization of default arguments. `false` for an ordinary call.
    pub default_call: bool,
    /// The declaration fills its own omitted arguments: a dependency declaration whose defaults
    /// are part of its declaring module, where that module's compilation realizes them as one
    /// entry taking every operand and a mask of the omitted ones. A call omitting a computed
    /// default to such a declaration keeps the declaration's identity, with
    /// [`Self::default_call`] set; no platform `$default` symbol is named.
    pub defaults_from_declaration: bool,
    /// [`Self::defaults_from_declaration`] holds because the declaration's compiled entry takes
    /// the mask of omitted arguments after these synthetic parameters, which a compiler plugin's
    /// transformation appended. The provider only reports the tail; whether it is a calling
    /// convention the call can pass is for an enabled plugin to authenticate.
    pub transformed_entry_tail: Option<Box<[Ty]>>,
    /// For a generic `vararg` callable resolved with a bound element type (`listOf<Long>(…)` →
    /// `Long`): the *logical* element type the trailing arguments adapt to. `None` for a non-vararg
    /// call or when the element type is not recovered. The backend uses it to coerce each packed
    /// element to that type before boxing (an integer literal in `listOf<Long>(3)` becomes a boxed
    /// `Long`, not `Integer`), since the JVM array element is erased to `Object`.
    pub vararg_elem: Option<Ty>,
    /// Source-level value-parameter slot occupied by [`Self::vararg_elem`], excluding an extension
    /// receiver. This must travel with the selected callable: a generic `vararg T` can specialize
    /// logically to `String` while its physical slot remains `Object[]`, so lowering cannot safely
    /// rediscover the slot by comparing element types. `None` for a non-element-form call.
    pub vararg_index: Option<usize>,
    /// The callee's generic `Signature` (an opaque backend token), kept so an arg-binding SELECTOR can
    /// recover the substituted return (`fold`'s `R` from the initial value, `let`'s `R` from the lambda)
    /// when picking this overload out of a [`FunctionSet`]. `None` when the callable has no generic
    /// signature. The front end never parses it — only the platform's resolution helpers do.
    pub signature: Option<String>,
    /// Which source produced this callable — the lowerer's cue for the emit form. [`Origin::Library`]
    /// for a classpath callable; [`Origin::Module`] (with its facade) for a current-/sibling-module one.
    pub origin: Origin,
    /// For an EXTENSION callable: its DECLARED receiver source type, un-erased (`fun Result<T>.getOrThrow`
    /// → `Some(Obj("kotlin/Result", …))`). A generic type-variable receiver (`fun <T> T.foo`) is `None` —
    /// it erases to `Object` and carries no value-class identity. `None` for a non-extension callable.
    /// The value-class pass reads this (via `IrFile::ext_call_source_receiver`) to decide whether a boxed
    /// extension receiver must unbox to the value class's underlying; `params[0]` is already erased and
    /// cannot make that distinction. This is the un-erased-source-type down payment on task B.
    pub source_receiver: Option<Ty>,
    /// Annotation class identities declared on this callable. Consumers decide which annotations
    /// affect resolution/emission; the library layer only records their qualified identities.
    pub annotations: Vec<crate::types::TypeName>,
    /// The same annotations as typed applications, arguments included, for the providers that
    /// decode them. A declaration that is copied rather than inherited (a delegation forwarder)
    /// carries these; empty where the provider records identities only.
    pub annotation_applications: Vec<crate::types::ResolvedAnnotation>,
    /// See [`LibraryMember::is_signature_polymorphic`]: the JVM resolves a call to this declaration
    /// against the call site's descriptor.
    pub signature_polymorphic: bool,
    /// The deprecation in effect for this dependency declaration, with the SYMBOL rendering a use's
    /// diagnostic names. A source declaration leaves it unset: its checked annotations state it.
    pub deprecation: Option<std::sync::Arc<crate::types::DeprecatedDeclaration>>,
    /// The return value status this dependency declaration records; `None` for a Java or
    /// current-module declaration, whose status the checker resolves from annotations.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
    /// The callee's DECLARED (un-erased, pre-substitution) parameter types in physical source order:
    /// leading contexts, then an extension receiver when present, then value parameters. An ordinary
    /// member's dispatch receiver is not included. This is the parameter analogue of
    /// [`Self::declared_ret`].
    ///
    /// [`Self::params`] is call-site-specialized and [`Self::physical_params`] is erased, so neither
    /// distinguishes `fun take(value: Result<T>)` (the `Object` slot consumes Result's unboxed carrier)
    /// from `fun <T> take(value: T)` selected with `T = Result<Int>` (the same `Object` slot consumes a
    /// boxed Result). Providers retain the declaration fact; a representation backend consumes it only
    /// after FIR has selected this exact callable identity.
    pub declared_params: Option<Box<[Ty]>>,
    /// Per logical parameter, the `crossinline`/`noinline` modifier an inline declaration wrote
    /// ([`InlineParameterModifier`]), extension receiver excluded. Retaining it on the selected
    /// external callable keeps target realization from inferring either modifier from an
    /// argument's type or from bytecode shape.
    pub inline_modifiers: Box<[InlineParameterModifier]>,
    /// Exact declaration type-parameter ordinals carrying Kotlin's `reified` modifier. This
    /// provider-normalized capability survives selection with the callable's stable identity.
    pub reified_type_parameter_ordinals: Box<[u32]>,
    /// The callee's DECLARED (un-erased, pre-substitution) return type, straight from `@Metadata` —
    /// the return analogue of [`Self::source_receiver`], carried for the same reason and read by the
    /// same pass. [`Self::ret`] is the SUBSTITUTED type, so `List<TokenBox>.get` and `A.create():
    /// A<String>` both look like "returns a value class, physically `Object`", though `get` hands back
    /// a BOX out of the generic slot `E` and `create` the erased carrier. Only non-null declared
    /// returns are recorded; a nullable value class really is boxed.
    pub declared_ret: Option<Ty>,
    /// The typealias the declared return type was spelled through (`fun f(): Names`).
    pub result_alias: Option<DeclaredResultAlias>,
    /// The declared results of the declarations this suspend callable overrides, as the core member
    /// hierarchy found them, nearest first; empty for a non-suspend one. A backend decides from them
    /// how the callable's own result crosses its continuation boundary.
    pub overridden_results: Box<[Ty]>,
    /// Where the declared result carries kotlinc's `EnhancedNullability`: the positions a Java
    /// result's overridden declarations fix not-null, with the result they were read from.
    pub enhanced_result: EnhancedResult,
    /// Number of LEADING context parameters (`context(a: A) fun f()`) in `params` — supplied
    /// implicitly by the caller, not positionally, so arity checks and argument mapping skip them.
    pub context_count: usize,
    /// The callable's declared contract, decoded from `@Metadata` — the effects the checker applies
    /// at call sites (`returns(…) implies …`, `callsInPlace`). `None` when it declares none.
    pub contract: Option<std::sync::Arc<crate::contracts::Contract>>,
    /// Strict-equality refinement promised by the declaration's `@EqualityBound` parameter.
    /// Provider-normalized semantic type; the physical parameter remains `Any?`.
    pub equality_bound: Option<Ty>,
    /// The metadata-primary generic signature (formal type parameters + receiver/param/return
    /// nodes), when the callable came from `@Metadata` with one. The checker reads this to bind a
    /// contract's type-parameter conclusions (`value is R`) at the call site — the JVM `Signature`
    /// in [`Self::signature`] is absent on krusty-emitted classes. Boxed: this struct rides the
    /// `ResolvedCall` enum, whose variant size must stay flat.
    pub generic_sig: Option<Box<GenericSig>>,
    /// The semantic singleton dispatch receiver for a member declared inside an `object` /
    /// `companion object` and brought into scope by `import Owner.name`.
    ///
    /// Kotlin's rule is that importing an object's member carries the object along as the implicit
    /// dispatch receiver; for a member EXTENSION the use site supplies the extension receiver and the
    /// singleton is the dispatch. Only its classifier crosses this boundary. A backend independently
    /// decides how to obtain the runtime value and how to invoke the selected member. `None` for every
    /// other callable.
    ///
    /// Boxed for the same reason as [`Self::generic_sig`]: this struct rides the `ResolvedCall` enum,
    /// whose variant size must stay flat, and only a vanishing fraction of callables carry one.
    pub singleton_dispatch: Option<Box<SingletonDispatch>>,
    /// Opaque platform target for this declaration's default-argument bridge. It is attached to the
    /// selected source callable and never participates in name or overload resolution.
    pub default_realization: Option<Box<DefaultCallRealization>>,
    /// Exact nonvirtual target selected by the provider (see [`LibraryMember::nonvirtual_realization`]):
    /// present only when the ordinary physical descriptor is not the legal nonvirtual entry point.
    pub nonvirtual_realization: Option<Box<NonvirtualCallRealization>>,
    /// Target call-site realizations supplied by declarations this callable may override. These
    /// candidates are provider-normalized facts; a backend selects one only through the checked
    /// override/target identities carried by IR.
    pub overridden_call_realizations: Box<[OverriddenCallRealization]>,
}

/// How a resolved function relates to the call's receiver — drives Kotlin overload precedence (a member
/// wins over an extension, both over a top-level function).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FnKind {
    /// A member of the receiver's type (or an inherited one).
    Member,
    /// An extension function on the receiver's type.
    Extension,
    /// A receiver-less top-level function.
    TopLevel,
}

/// The source-level call shape of one overload — the call-site facts the CHECKER needs that the erased
/// emit `descriptor` drops. Parallel to the LOGICAL parameter list (the receiver is NOT included, even
/// for an extension whose `callable.params` prepends it). Empty/zero `Default` means "not provided by
/// this source"; the federated consumer falls back as it did before the consolidation.
#[derive(Clone, Default, Debug)]
pub struct CallSig {
    /// Function type parameters annotated with Kotlin's internal `@OnlyInputTypes`.
    ///
    /// This is an inference policy, not parameter nullability: the inferred value of each named
    /// formal must be one of the proper types contributed by a call input (receiver, value
    /// argument, or expected result). Keeping the declaration-owned names here lets every provider
    /// expose the same rule without teaching resolution about stdlib function names.
    pub only_input_type_formals: Vec<String>,
    /// Declaration type-parameter ordinals carrying Kotlin's `reified` modifier. This is provider-
    /// normalized callable capability; call lowering uses it to distinguish a runtime reified
    /// argument from an ordinary substitution without inspecting source names.
    pub reified_type_parameter_ordinals: Vec<u32>,
    /// Parameter names, parallel to the logical params — maps named arguments (`f(x = 1)`) to positions.
    pub param_names: Vec<String>,
    /// Provider-published semantic identities parallel to the logical parameter list. Context
    /// roles are typed at the declaration boundary; consumers never rediscover them from `_`, an
    /// empty metadata name, or another spelling convention.
    pub parameter_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    /// Per logical param: whether it has a default value (so it may be omitted). Parallel to the params.
    pub param_defaults: ParamFlags,
    /// Per logical parameter: the declared type is annotated with Kotlin's internal `@Exact`, so
    /// applicability requires equality after generic substitution rather than ordinary subtyping.
    pub exact_params: ParamFlags,
    /// Per logical parameter: the declared type carries Kotlin's internal `@NoInfer`, so the
    /// argument is checked for applicability after inference but contributes no type-variable
    /// constraint itself.
    pub no_infer_params: ParamFlags,
    /// Per logical parameter: the declared type carries the Compose runtime's `@Composable` type
    /// annotation, so a function value passed for it is compiled with the composer and `$changed`
    /// parameters after its own.
    pub composable_params: ParamFlags,
    /// Per logical parameter, the resolved declaration carries
    /// `kotlin.internal.ImplicitIntegerCoercion`.
    pub implicit_integer_coercion: ParamFlags,
    /// Per logical param: if it is a function type `(A, B) -> R`, its inner param types `[A, B]` (to type
    /// a lambda argument's `it`/params); otherwise empty. Parallel to the params.
    pub lambda_param_types: Vec<Vec<Ty>>,
    /// Per logical param: `Some(receiver)` when the parameter is a receiver function type
    /// `Receiver.(...) -> R`. The checker binds that receiver as lambda `this` while using
    /// `lambda_param_types` for the receiver/value parameters recovered from the generic signature.
    pub lambda_receivers: Vec<Option<Ty>>,
    /// Per logical param: whether it is a receiver function type, even when metadata cannot name a
    /// concrete receiver class because the receiver is a type parameter (`T.() -> R`).
    pub lambda_receiver_params: ParamFlags,
    /// Leading context receiver count for each function-typed parameter.
    pub lambda_context_counts: Vec<usize>,
    /// Per logical param: its `crossinline`/`noinline` modifier ([`InlineParameterModifier`]).
    /// Parallel to the params; empty when the source publishes none.
    pub inline_modifiers: Vec<InlineParameterModifier>,
    /// Per logical Java parameter, whether nullable arguments are accepted.
    pub platform_nullable_params: ParamFlags,
    /// Per logical Java parameter, whether it was flexible and an overridden declaration fixed it
    /// not-null, so it is read as rigid and keeps the enhancement mark a forwarder checks.
    pub enhanced_params: ParamFlags,
    /// Java signature enhancement of the declared result's nullability.
    pub result_enhancement: ResultEnhancement,
    /// Minimum arguments a caller must supply (params beyond this have defaults). 0 by default.
    pub required: usize,
    /// True if a logical param is `vararg` (callers pack values into its array).
    pub vararg: bool,
    pub vararg_index: Option<usize>,
    /// A callable-reference specialization's reading of the vararg, never published by a provider:
    /// kotlinc mapped the reference's last input onto the vararg as its whole array, and then bound
    /// the vararg's element type to that input
    /// ([`Quirk::VarargReferenceTakesTypeVariableInputAsElement`], KT-90169). The adapter still
    /// collects the input as one element, but the reference reports no vararg conversion.
    ///
    /// [`Quirk::VarargReferenceTakesTypeVariableInputAsElement`]: crate::kotlin_version::Quirk::VarargReferenceTakesTypeVariableInputAsElement
    pub vararg_element_mapped_whole: bool,
    /// The declaration's parameter names are not stable, so a call cannot pass an argument by
    /// name (kotlinc's `hasStableParameterNames == false`): every Java declaration. Providers
    /// publish it at their boundary; consumers never ask where a callable came from.
    pub non_stable_parameter_names: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ParamList {
    pub visibility: Visibility,
    pub names: Vec<String>,
    pub defaults: ParamFlags,
    /// Declared Kotlin parameter types, parallel to [`Self::names`]. Empty only when the provider cannot
    /// recover the semantic signature. Constructor selection must never replace these with storage types.
    pub types: Vec<Ty>,
    /// Per parameter: whether its declared type is a RECEIVER function type (`Recv.() -> R`). The JVM
    /// descriptor and `Signature` both erase that to a plain `FunctionN`, so only the source-level
    /// metadata carries it — and without it a lambda argument gets no implicit receiver, leaving a bare
    /// member call inside unresolved. Empty when the origin records no per-parameter types.
    pub recv_fun: ParamFlags,
    pub vararg: Option<usize>,
    /// Present only when this is a provider-normalized annotation application shape rather than a
    /// constructor parameter list. The checker consumes the policy without asking whether the
    /// declaration came from source, Kotlin metadata, or a Java classfile.
    pub annotation: Option<AnnotationParameterPolicy>,
}

// Call and parameter metadata are independent inputs to slot assignment.
#[allow(clippy::too_many_arguments)]
pub fn map_call_args<T: Copy>(
    args: &[T],
    names: Option<&[Option<String>]>,
    param_names: &[String],
    parameter_count: usize,
    required: usize,
    param_defaults: &[bool],
    vararg: Option<usize>,
    trailing_lambda: bool,
) -> Result<Vec<Option<T>>, CallArgMappingFailure> {
    let mut slots = vec![None; parameter_count];
    let mut positional = 0usize;
    let mut seen_named = false;
    let mut vararg_named = false;
    // Once a positional argument starts an unbound vararg, following positional arguments remain
    // elements of that same parameter. A later parameter can only be supplied by name; advancing
    // by source argument index would incorrectly occupy it and make the later named argument look
    // duplicated (`f(first = 1, "a", "b", tail = 2)`).
    let mut positional_vararg_active = false;
    let mut named_order_matches = true;
    let mut errors = Vec::new();
    let mut recovery_argument = None;

    for (argument_index, &argument) in args.iter().enumerate() {
        match names
            .and_then(|names| names.get(argument_index))
            .and_then(Option::as_ref)
        {
            Some(name) => {
                seen_named = true;
                let Some(parameter_index) = param_names
                    .iter()
                    .take(parameter_count)
                    .position(|parameter| parameter == name)
                else {
                    errors.push(CallArgMappingError::NoParameterNamed {
                        name: name.clone(),
                        argument: argument_index,
                    });
                    continue;
                };
                named_order_matches &= parameter_index == argument_index;
                if slots[parameter_index].is_some() {
                    errors.push(CallArgMappingError::AlreadyPassed {
                        argument: argument_index,
                    });
                    continue;
                }
                if vararg == Some(parameter_index) {
                    vararg_named = true;
                }
                slots[parameter_index] = Some(argument);
            }
            None => {
                let is_trailing_lambda = trailing_lambda && argument_index + 1 == args.len();
                if is_trailing_lambda {
                    let last = parameter_count.checked_sub(1);
                    if vararg == last {
                        errors.push(CallArgMappingError::TrailingLambdaOnVararg {
                            argument: argument_index,
                        });
                    } else if let Some(parameter_index) =
                        last.filter(|&index| slots[index].is_none())
                    {
                        slots[parameter_index] = Some(argument);
                    } else {
                        errors.push(CallArgMappingError::TooManyArguments {
                            argument: argument_index,
                            expected: parameter_count,
                        });
                    }
                    continue;
                }

                if seen_named {
                    if positional_vararg_active {
                        continue;
                    }
                    if named_order_matches && argument_index >= parameter_count {
                        // Overflow past the parameter list is legal when a vararg absorbs it
                        // (`f(a = 1, "x", "y")` — the extras are its elements, reconstructed by
                        // the slot-map contract), unless the vararg was already bound BY NAME.
                        if vararg.is_some() && !vararg_named {
                            continue;
                        }
                        errors.push(CallArgMappingError::TooManyArguments {
                            argument: argument_index,
                            expected: parameter_count,
                        });
                        continue;
                    }
                    let slot = if named_order_matches
                        && argument_index < parameter_count
                        && slots[argument_index].is_none()
                    {
                        Some(argument_index)
                    } else {
                        None
                    };
                    if let Some(parameter_index) = slot {
                        slots[parameter_index] = Some(argument);
                        positional_vararg_active = vararg == Some(parameter_index) && !vararg_named;
                        named_order_matches &= parameter_index == argument_index;
                    } else {
                        recovery_argument.get_or_insert(argument_index);
                        errors.push(CallArgMappingError::PositionalAfterNamed {
                            argument: argument_index,
                        });
                    }
                } else {
                    if vararg == Some(positional) {
                        if slots[positional].is_none() {
                            slots[positional] = Some(argument);
                        }
                        continue;
                    }
                    if positional >= parameter_count {
                        errors.push(CallArgMappingError::TooManyArguments {
                            argument: argument_index,
                            expected: parameter_count,
                        });
                        continue;
                    }
                    slots[positional] = Some(argument);
                    positional += 1;
                }
            }
        }
    }

    // kotlinc names every unfilled required parameter beside an unknown argument name. Other
    // structural rejections leave the call's parameters unmatched, so they report nothing more.
    let unknown_names_only = !errors.is_empty()
        && errors
            .iter()
            .all(|error| matches!(error, CallArgMappingError::NoParameterNamed { .. }));
    if errors.is_empty()
        || unknown_names_only
        || (recovery_argument.is_some()
            && errors
                .iter()
                .all(|error| matches!(error, CallArgMappingError::PositionalAfterNamed { .. })))
    {
        for (parameter_index, slot) in slots.iter().enumerate() {
            let has_default = vararg == Some(parameter_index)
                || if param_defaults.is_empty() {
                    parameter_index >= required
                } else {
                    param_defaults
                        .get(parameter_index)
                        .copied()
                        .unwrap_or(false)
                };
            if slot.is_none() && !has_default {
                errors.push(CallArgMappingError::MissingRequired {
                    name: param_names
                        .get(parameter_index)
                        .cloned()
                        .unwrap_or_else(|| format!("p{parameter_index}")),
                });
            }
        }
    }

    if errors.is_empty() {
        Ok(slots)
    } else {
        Err(CallArgMappingFailure { errors })
    }
}

/// One overload in a [`FunctionSet`]: the full platform-neutral shape of a single function the front end
/// needs, in ONE place — no follow-up metadata calls. `callable` is the opaque emit handle (the platform
/// emitter consumes it; the front end never inspects it).
#[derive(Clone)]
pub struct FunctionInfo {
    pub kind: FnKind,
    /// Declaration input slots and receiver bindings retained before classifier application.
    /// An unapplied candidate still carries its declaration directly in `semantic_signature`.
    pub(crate) source_inputs: Option<Box<SourceInputDeclaration>>,
    /// Provider-owned override-slot identity for declarations whose platform compatibility differs
    /// from their source-language signature. This is distinct from the physical emit handle.
    pub(crate) provider_override_slot: Option<ProviderOverrideSlot>,
    /// How this declaration's declaring language matches its inputs against an inherited
    /// declaration's, when that differs from how calls see them. Parallel to
    /// [`Self::semantic_params`]: a `Some` slot matches an inherited input of exactly that
    /// classifier, whatever its arguments, as kotlinc's Java override checker matches a raw Java
    /// `AtomicReference` with a Kotlin `AtomicReference<Int>` by their JVM erasure while callers
    /// still pass a Java `AtomicReference`; a `None` slot compares as usual. The relation is
    /// one-directional, so an inherited declaration is always compared by its own inputs.
    pub(crate) override_inputs: Option<Box<[Option<TypeName>]>>,
    /// The declaring language has no extension receivers (Java), so its provider publishes that
    /// this member overrides an inherited Kotlin extension by taking the receiver as its first
    /// parameter, as kotlinc's Java override checker matches them.
    pub(crate) receiver_as_first_parameter: bool,
    /// Provider-normalized receiver-less declaration in a classifier's static namespace. The
    /// checker uses this only as source call shape; target realization remains on the callable.
    pub classifier_static: bool,
    /// The classifier of a `companion { … }` block member or `companion fun C.name`: named through
    /// the classifier with no value operand, so providers publish it as a receiver-less candidate.
    pub associated_classifier: Option<TypeName>,
    /// Classifier whose lexical body owns access to this companion-block declaration.
    pub associated_access_owner: Option<TypeName>,
    /// The extension/member receiver type; `None` for a top-level function.
    pub receiver: Option<Ty>,
    pub ret: ReturnInfo,
    /// `inline`, `@InlineOnly` (`inline_only`), and friends — from `@Metadata`.
    pub flags: FnFlags,
    /// The opaque platform callable (owner/name/descriptor on JVM) + its resolved `params`/`ret`. Reuses
    /// [`LibraryCallable`]; the front end reads `params`/`ret` and passes the whole thing to the emitter.
    pub callable: LibraryCallable,
    /// The callee's Kotlin visibility. The pre-context resolver treated non-`Public` as "no legal call
    /// site" (an `@InlineOnly` is included only when it will SPLICE); the context-aware `accessible(...)`
    /// gate refines that for `protected`/`internal`. Read `public()` for the legacy public-only predicate.
    pub visibility: Visibility,
    /// For a member or extension overload, the receiver-MRO rung it was found at (0 = the receiver's
    /// own type, increasing up the supertype chain). Top-level overloads use 0; `u32::MAX` marks a
    /// candidate that must never preempt a real rung.
    pub receiver_rank: u32,
    /// Scope-tower rung of an extension candidate (0 = nearest). Members and top-level declarations
    /// use 0. Applicability is evaluated per scope rung before receiver specificity, so an
    /// inapplicable same-file extension can fall through to an imported declaration without letting
    /// a less-specific receiver at a nearer rung lose to a more-specific receiver farther away.
    pub scope_rank: u32,
    /// Semantic name-scope rung corresponding to [`Self::scope_rank`]. Unlike declaration
    /// [`Origin`], this remains correct when an imported callable comes from the current module.
    pub scope_rung: CallableScopeRung,
    /// Provider-specific tie-break key within an otherwise applicable overload set. Lower is preferred.
    /// Consumers treat it as opaque selection data.
    pub overload_rank: u32,
    /// Parsed generic signature, if the provider has one. Carries type-variable binding facts with the
    /// overload instead of making consumers parse backend signature strings after selection.
    pub generic_sig: Option<GenericSig>,
    pub projected_return_hazard: bool,
    /// The source-level call shape (defaults, named params, lambda param types, vararg) the checker needs
    /// beyond the erased descriptor. `Default` (empty) when the source doesn't provide it.
    pub call_sig: CallSig,
    /// File-independent values for source defaults, parallel to the callable's value parameters.
    pub default_values: Vec<Option<DefaultValue>>,
    /// Number of leading context parameters in the logical parameter list.
    pub context_count: usize,
    /// Declaring file in the current module, retained before parser declaration ids are assigned.
    /// Dependency and platform callables leave this unset.
    pub source_file: Option<u32>,
    /// Source declaration key for a current-module callable; classpath callables leave this unset.
    pub source_key: Option<(u32, u32)>,
    /// Parser-independent current-module identity retained by checked FIR.
    pub stable_declaration: Option<crate::fir::DeclarationId>,
    /// Exact AST-backed member coordinate; top-level declarations use [`Self::source_key`] instead.
    pub source_member: Option<SourceMember>,
    /// Language-defined callable contributed by the classifier itself rather than by its companion
    /// value. It travels on the same candidate structure so the checker can combine both facets and
    /// run overload selection once.
    pub implicit_classifier_callable: Option<ImplicitClassifierCallable>,
    /// The classifier this candidate constructs when it is a constructor. A constructor travels on
    /// the same candidate structure as the functions it competes with: Kotlin places an `inner`
    /// constructor reached through a value of the outer class (`outer.Inner(args)`) in the
    /// receiver's member level beside same-named member functions; selection runs once over both
    /// and the constructor path then materializes the selected declaration.
    pub constructor: Option<ConstructorCandidate>,
    /// The alias selected on the caller's scope tower for this constructor candidate.
    pub(crate) constructor_alias: Option<Box<ConstructorAlias>>,
    /// This declaration's identity as its classifier declares it, before a hierarchy rung applies
    /// the receiver's type arguments (`Map.get(K): V?`, not `Map.get(String): Int?`). Recorded once,
    /// when the declaration is first specialized; an override records it as what it overrides.
    pub(crate) declaration_identity: Option<Box<crate::types::OverriddenDeclaration>>,
}

/// Where an extension receiver sits among a callable's PHYSICAL parameters. Kotlin puts the leading
/// context parameters ahead of it (`context(c: C) fun R.f(x: X)` signs `(C, R, X)`), so the receiver
/// index is the context count, not zero. Non-extensions have no receiver slot at all.
pub fn extension_receiver_index(is_extension: bool, context_count: usize) -> Option<usize> {
    is_extension.then_some(context_count)
}

/// The LOGICAL parameter list — the physical one with the extension receiver removed and the context
/// prefix kept. It stays a borrow in the overwhelmingly common receiver-at-zero case (no context
/// parameters), and only a context extension pays for the splice.
fn drop_extension_receiver(
    params: &[Ty],
    is_extension: bool,
    context_count: usize,
) -> Cow<'_, [Ty]> {
    match extension_receiver_index(is_extension, context_count) {
        None => Cow::Borrowed(params),
        Some(0) => Cow::Borrowed(params.get(1..).unwrap_or(&[])),
        Some(index) if index >= params.len() => Cow::Borrowed(params),
        Some(index) => {
            let mut out = params.to_vec();
            out.remove(index);
            Cow::Owned(out)
        }
    }
}

impl FunctionInfo {
    pub fn is_extension(&self) -> bool {
        self.kind == FnKind::Extension
    }

    pub fn semantic_receiver(&self) -> Option<Ty> {
        self.generic_sig
            .as_ref()
            .and_then(|signature| signature.receiver)
            .or(self.receiver)
    }

    pub fn semantic_params(&self) -> Cow<'_, [Ty]> {
        self.generic_sig.as_ref().map_or_else(
            || {
                drop_extension_receiver(
                    &self.callable.params,
                    self.is_extension(),
                    self.context_count,
                )
            },
            |signature| Cow::Borrowed(signature.params.as_slice()),
        )
    }

    /// Parameters written at the call site. Extension receivers and leading context parameters are
    /// supplied independently, so neither belongs in source argument mapping.
    pub fn value_params(&self) -> Cow<'_, [Ty]> {
        match self.semantic_params() {
            Cow::Borrowed(params) => Cow::Borrowed(&params[self.context_count.min(params.len())..]),
            Cow::Owned(mut params) => {
                params.drain(..self.context_count.min(params.len()));
                Cow::Owned(params)
            }
        }
    }

    /// Parameters after overload selection has applied receiver, argument, and expected-result
    /// constraints. Raw declaration parameters remain available through [`Self::semantic_params`].
    pub fn applied_params(&self) -> Cow<'_, [Ty]> {
        self.applied_layout(&self.callable.params)
    }

    /// `params`, laid out like this callable's physical parameters, in the layout of
    /// [`Self::applied_params`].
    pub fn applied_layout<'p>(&self, params: &'p [Ty]) -> Cow<'p, [Ty]> {
        drop_extension_receiver(params, self.is_extension(), self.context_count)
    }

    /// The selected Kotlin parameter shape after combining receiver/class specialization from the
    /// semantic signature with this call site's method-type-argument specialization.
    fn selected_semantic_params(&self) -> Vec<Ty> {
        let declared = self.semantic_params();
        let applied = self.applied_params();
        let Some(signature) = self.generic_sig.as_ref() else {
            return applied.into_owned();
        };
        if declared.as_ref() == applied.as_ref() {
            return applied.into_owned();
        }
        if signature.formals.is_empty() {
            return declared.into_owned();
        }

        fn merge_method_arguments(
            declared: Ty,
            selected: Ty,
            formals: &[crate::types::TyParamName],
        ) -> Ty {
            match (declared.kind(), selected.kind()) {
                (TyKind::TyParam(formal, _) | TyKind::Var(formal, _), _)
                    if formals.contains(&formal) =>
                {
                    selected
                }
                (TyKind::Obj(name, arguments), TyKind::Obj(selected_name, selected_arguments))
                    if name == selected_name && arguments.len() == selected_arguments.len() =>
                {
                    let merged = arguments
                        .iter()
                        .copied()
                        .zip(selected_arguments.iter().copied())
                        .map(|(declared, selected)| {
                            merge_method_arguments(declared, selected, formals)
                        })
                        .collect::<Vec<_>>();
                    if merged.as_slice() != arguments {
                        Ty::obj_args_name(name, &merged)
                    } else {
                        declared
                    }
                }
                (TyKind::Fun(function), TyKind::Fun(selected_function))
                    if function.params.len() == selected_function.params.len()
                        && function.context_count == selected_function.context_count
                        && function.has_receiver == selected_function.has_receiver
                        && function.suspend == selected_function.suspend =>
                {
                    let params = function
                        .params
                        .iter()
                        .copied()
                        .zip(selected_function.params.iter().copied())
                        .map(|(declared, selected)| {
                            merge_method_arguments(declared, selected, formals)
                        })
                        .collect::<Vec<_>>();
                    let ret = merge_method_arguments(function.ret, selected_function.ret, formals);
                    if params.as_slice() != function.params || ret != function.ret {
                        Ty::fun_with_shape(
                            params,
                            ret,
                            function.context_count,
                            function.has_receiver,
                            function.suspend,
                        )
                    } else {
                        declared
                    }
                }
                (TyKind::Nullable(inner), TyKind::Nullable(selected_inner)) => {
                    Ty::nullable(merge_method_arguments(inner, selected_inner, formals))
                }
                (TyKind::PlatformNullable(inner), TyKind::PlatformNullable(selected_inner)) => {
                    Ty::platform_nullable(merge_method_arguments(inner, selected_inner, formals))
                }
                (TyKind::MutabilityFlexible(inner), TyKind::MutabilityFlexible(selected_inner)) => {
                    Ty::mutability_flexible(merge_method_arguments(inner, selected_inner, formals))
                }
                (TyKind::InProjection(inner), TyKind::InProjection(selected_inner)) => {
                    Ty::in_projection(merge_method_arguments(inner, selected_inner, formals))
                }
                (TyKind::OutProjection(inner), TyKind::OutProjection(selected_inner)) => {
                    Ty::out_projection(merge_method_arguments(inner, selected_inner, formals))
                }
                (TyKind::StarProjection(inner), TyKind::StarProjection(selected_inner)) => {
                    Ty::star_projection(merge_method_arguments(inner, selected_inner, formals))
                }
                _ => declared,
            }
        }

        declared
            .iter()
            .copied()
            .zip(applied.iter().copied())
            .map(|(declared, selected)| {
                merge_method_arguments(declared, selected, &signature.formals)
            })
            .collect()
    }

    pub fn semantic_signature(&self) -> Cow<'_, GenericSig> {
        match self.generic_sig.as_ref() {
            Some(signature) if signature.receiver.is_none() && self.receiver.is_some() => {
                // Some metadata providers keep the extension receiver on `FunctionInfo` while the
                // parsed generic method shape contains only value parameters. The receiver is still
                // a semantic generic constraint (`T : Iterable<*>` calling `Iterable<E>.withIndex`
                // must infer `E` from the bound), so present one complete signature to every caller.
                let mut signature = signature.clone();
                signature.receiver = self.receiver;
                Cow::Owned(signature)
            }
            Some(signature) => Cow::Borrowed(signature),
            None => Cow::Owned(GenericSig {
                formals: Vec::new(),
                formal_bounds: Vec::new(),
                receiver: self.receiver,
                params: self.semantic_params().to_vec(),
                ret: self.callable.ret,
                return_policy: GenericReturnPolicy::Exact,
            }),
        }
    }

    pub fn plain(kind: FnKind, receiver: Option<Ty>, callable: LibraryCallable) -> Self {
        let logical_parameter_count = callable
            .params
            .len()
            .saturating_sub(usize::from(kind == FnKind::Extension));
        FunctionInfo {
            kind,
            source_inputs: None,
            provider_override_slot: None,
            override_inputs: None,
            receiver_as_first_parameter: false,
            classifier_static: false,
            associated_classifier: None,
            associated_access_owner: None,
            receiver,
            ret: ReturnInfo::default(),
            flags: FnFlags::default(),
            callable,
            visibility: Visibility::Public,
            receiver_rank: 0,
            scope_rank: 0,
            scope_rung: CallableScopeRung::Unscoped,
            overload_rank: 0,
            generic_sig: None,
            projected_return_hazard: false,
            call_sig: CallSig::metadata_plain(logical_parameter_count),
            default_values: Vec::new(),
            context_count: 0,
            source_file: None,
            source_key: None,
            stable_declaration: None,
            source_member: None,
            implicit_classifier_callable: None,
            constructor: None,
            constructor_alias: None,
            declaration_identity: None,
        }
    }

    /// The legacy public-only accessibility predicate (`visibility == Public`) — what the resolver's
    /// pre-context filters used. The context-aware `accessible(...)` gate supersedes this per call site.
    pub fn public(&self) -> bool {
        self.visibility.is_public()
    }

    /// Materialize this selected overload as an instance-member emit handle with a caller-chosen logical
    /// return. Metadata flags that affect emission stay coupled to the selected overload.
    pub fn member_with_return(&self, ret: Ty) -> LibraryMember {
        let mut member = LibraryMember::new(
            self.callable.name.clone(),
            // Selection has already applied receiver and method type arguments to this Kotlin
            // parameter shape. The ABI shape remains independently available below.
            self.selected_semantic_params(),
            ret,
            self.callable.descriptor.clone(),
        );
        member.physical_params = self.callable.physical_params.clone();
        member.physical_name = self.callable.physical_name.clone();
        member.physical_parameter_plan = self.callable.physical_parameter_plan.clone();
        member.owner = Some(self.callable.owner);
        member.declaration_owner = self.callable.declaration_owner;
        member.physical_ret = self.callable.physical_ret;
        // Preserve the selected declaration's pre-substitution results when a generic `FunctionInfo`
        // is materialized as an instance-member emit handle. The logical `ret` above is deliberately
        // caller-specialized: `Factory.invoke(): TokenBox<String>` and `List<TokenBox<String>>.get()`
        // both specialize to `TokenBox<String>` and physically return `Object`, and only the
        // declarations say the former hands back an unboxed carrier. Without them every consumer,
        // the operator-invoke path included, would unbox a real carrier as though it were a box.
        member.declared_ret = self.callable.declared_ret;
        member.result_alias = self.callable.result_alias;
        member.overridden_results = self.callable.overridden_results.clone();
        member.enhanced_result = self.callable.enhanced_result.clone();
        member.signature = self.callable.signature.clone();
        member.default_values = self.default_values.clone();
        member.default_realization = self.callable.default_realization.clone();
        member.external_default_provider = self.callable.external_default_provider;
        member.nonvirtual_realization = self.callable.nonvirtual_realization.clone();
        member.generic_sig = self.generic_sig.clone();
        member.declared_params = self.callable.declared_params.clone();
        member.projected_return_hazard = self.projected_return_hazard;
        member.inline = self.flags.inline;
        member.inline_body_plan = self.callable.inline_body_plan.clone();
        member.reified = self.flags.reified;
        member.annotations = self.callable.annotations.clone();
        member.annotation_applications = self.callable.annotation_applications.clone();
        member.deprecation = self.callable.deprecation.clone();
        member.visibility = self.visibility;
        member.set_suspend(self.flags.suspend);
        member.set_is_operator(self.flags.operator);
        member.set_is_infix(self.flags.infix);
        member.set_is_abstract(self.flags.is_abstract);
        member.set_is_final(self.flags.is_final);
        member.set_deprecated_hidden(self.flags.deprecated_hidden);
        member.set_signature_polymorphic(self.flags.signature_polymorphic);
        member.set_is_classifier_static(self.classifier_static);
        member.return_value_status = self.flags.return_value_status;
        // Interface-ness travels with the selected overload for the same reason `suspend` does: it is a
        // fact about the DECLARATION, and the emit site may have no way to re-derive it (a mapped
        // builtin's JVM owner has no class file on a JDK-less classpath). Round-tripping the member
        // through `FunctionInfo` must not lose it, or the call emits `invokevirtual` on an interface.
        member.set_is_interface(self.callable.owner_is_interface);
        member.realization = self
            .callable
            .compiler_intrinsic
            .map(MemberRealization::Intrinsic)
            .unwrap_or(self.callable.member_realization);
        // Keep source call shape coupled to the selected overload.
        member.call_sig = self.call_sig.clone();
        member.context_count = self.context_count;
        member.contract = self.callable.contract.clone();
        member.implicit_classifier_callable = self.implicit_classifier_callable;
        member.plugin_expression = self.callable.plugin_expression;
        member.external_identity = self.callable.external_identity;
        member.external_property_identity = self.callable.external_property_identity;
        member.semantic_role = self.callable.semantic_role;
        member.overridden_declarations = self.callable.overridden_declarations.clone();
        member.singleton_dispatch = self.callable.singleton_dispatch.clone();
        member.stable_declaration = self.stable_declaration;
        member.source_member = self.source_member;
        member
    }
}

/// Function metadata flags, decoded once from `@Metadata`.
#[derive(Clone, Copy, Default, Debug)]
pub struct FnFlags {
    /// `inline` / non-public `@InlineOnly` inline-ness, in one field (was `inline` + `inline_only`).
    pub inline: InlineKind,
    /// At least one callable type parameter carries Kotlin's `reified` modifier. This is distinct
    /// from [`InlineKind::MustInline`], which also covers non-reified `@InlineOnly` declarations.
    pub reified: bool,
    /// `suspend` — decoded from `@Metadata` (the `IS_SUSPEND` function flag). A call to a suspend
    /// function is a coroutine suspension point (the JVM lowering threads a `Continuation`).
    pub suspend: bool,
    /// Kotlin's `operator` modifier. Call conventions such as `receiver(args)` must filter on this
    /// semantic flag; JVM method names alone cannot distinguish an explicit `.invoke()` declaration.
    pub operator: bool,
    /// Kotlin's `infix` modifier. Infix syntax admits only declarations carrying this flag; an
    /// ordinary same-named member remains callable through dot syntax but does not shadow an infix
    /// extension.
    pub infix: bool,
    /// The declaration has no implementation. Ordinary virtual calls may select it because dispatch
    /// reaches a concrete override; a non-virtual `super` call must continue to another direct
    /// supertype instead.
    pub is_abstract: bool,
    /// The declaration cannot be overridden. This is source modality, independent of a target's
    /// physical access flags.
    pub is_final: bool,
    /// The declaration remains available to override matching but is absent from ordinary call
    /// resolution because it is `@Deprecated(level = HIDDEN)`.
    pub deprecated_hidden: bool,
    /// See [`LibraryMember::inherited_by_delegation`].
    pub inherited_by_delegation: bool,
    /// See [`LibraryMember::is_signature_polymorphic`].
    pub signature_polymorphic: bool,
    /// See [`LibraryMember::return_value_status`]. A current-module declaration leaves this `None`:
    /// its status is derived from its override edges after they are frozen.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
}

/// All overloads of one function name applicable to a call — members AND extensions AND top-level, in one
/// query, each tagged with its [`FnKind`] so the caller applies Kotlin precedence and picks (e.g. by the
/// lambda's return type for `@OverloadResolutionByLambdaReturnType`). The consolidation that replaces the
/// scattered callable / `is_inline` / return-overload / nullable lookups.
#[derive(Clone, Default)]
pub struct FunctionSet {
    pub overloads: Vec<FunctionInfo>,
}

impl FunctionSet {
    pub fn top_level(&self) -> impl Iterator<Item = &FunctionInfo> {
        self.overloads.iter().filter(|o| o.kind == FnKind::TopLevel)
    }

    pub fn into_top_level(self) -> impl Iterator<Item = FunctionInfo> {
        self.overloads
            .into_iter()
            .filter(|o| o.kind == FnKind::TopLevel)
    }

    pub fn into_single_top_level(self) -> Option<FunctionInfo> {
        let mut top_level = self.into_top_level();
        top_level.next().filter(|_| top_level.next().is_none())
    }

    pub fn into_top_level_with_param_names(self) -> impl Iterator<Item = FunctionInfo> {
        self.into_top_level()
            .filter(|o| o.call_sig.has_param_names())
    }

    pub fn has_top_level_arity(&self, arity: usize) -> bool {
        self.top_level()
            .any(|overload| overload.semantic_params().len() == arity)
    }
}

/// How a resolved PROPERTY relates to the access's receiver — the property analogue of [`FnKind`]
/// (member wins over extension; a top-level property has no receiver).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PropKind {
    /// A property of the receiver's type (or an inherited one).
    Member,
    /// An extension property on the receiver's type.
    Extension,
    /// An extension property declared as an instance member. The implicit declaring-class receiver
    /// dispatches the accessor; the extension receiver occupies a semantic parameter slot.
    MemberExtension,
    /// A receiver-less top-level property.
    TopLevel,
}

/// Source availability of a property's independently declared accessors.
///
/// `@Deprecated(level = HIDDEN)` removes only the accessor carrying it: a hidden getter does not
/// remove the setter from write selection, and a hidden setter does not remove the getter from read
/// selection. Providers normalize that declaration fact here while the accessor identities are in
/// hand; selectors consume it without reopening annotations or inferring an accessor from a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyAccessorAvailability {
    pub getter: bool,
    pub setter: bool,
}

impl Default for PropertyAccessorAvailability {
    fn default() -> Self {
        Self {
            getter: true,
            setter: true,
        }
    }
}

/// Whether repeated reads of a selected property are semantically guaranteed to observe the same
/// value. Providers derive this from declaration facts; the checker combines an overridable read
/// with the receiver's finality instead of reopening provider-specific declarations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PropertyReadStability {
    /// A context-dependent read or a dependency property with no usable stability facts.
    #[default]
    Unstable,
    /// A setter permits another write between reads.
    Mutable,
    /// A custom getter can return a different value on each read.
    CustomGetter,
    /// The read calls a delegate instead of a default backing-field getter.
    Delegated,
    /// A final default-getter `val`.
    Stable,
    /// An open default-getter `val`, stable only through a statically final receiver classifier.
    StableOnFinalReceiver,
    /// A final default-getter `val` that is a component of a value class declared in another
    /// module. kotlinc smart-casts it only under `AllowSmartCastsOnValueClassUnderlyingProperties`;
    /// any other property of another module is unstable.
    ValueClassComponentOfOtherModule,
}

/// Declaration-owned getter facts, before a read supplies its receiver.
#[derive(Clone, Copy)]
pub(crate) enum PropertyGetterKind {
    Default,
    Custom,
    Delegated,
    Unavailable,
}

impl PropertyReadStability {
    pub(crate) fn from_declaration(
        mutable: bool,
        getter: PropertyGetterKind,
        open: bool,
        has_context_parameters: bool,
    ) -> Self {
        if mutable {
            return Self::Mutable;
        }
        match getter {
            PropertyGetterKind::Custom => Self::CustomGetter,
            PropertyGetterKind::Delegated => Self::Delegated,
            PropertyGetterKind::Unavailable => Self::Unstable,
            PropertyGetterKind::Default if has_context_parameters => Self::Unstable,
            PropertyGetterKind::Default if open => Self::StableOnFinalReceiver,
            PropertyGetterKind::Default => Self::Stable,
        }
    }

    /// What a module other than the declaring one may rely on: kotlinc treats another module's
    /// property as unstable, except a final default-getter component of a value class, which it
    /// smart-casts under `AllowSmartCastsOnValueClassUnderlyingProperties`.
    pub(crate) fn across_modules(self, value_class_component: bool) -> Self {
        if value_class_component && self == Self::Stable {
            Self::ValueClassComponentOfOtherModule
        } else {
            Self::Unstable
        }
    }

    pub(crate) fn permits(
        self,
        receiver_is_final: bool,
        smart_cast_value_class_components: bool,
    ) -> bool {
        matches!(self, Self::Stable)
            || (receiver_is_final && matches!(self, Self::StableOnFinalReceiver))
            || (smart_cast_value_class_components
                && matches!(self, Self::ValueClassComponentOfOtherModule))
    }
}

/// One property declaration a source exposes, arg-independent — the property analogue of
/// [`FunctionInfo`], so a resolver can query properties symmetrically with `functions`.
///
/// The type is carried as a Kotlin-level [`Ty`] (a type variable is a [`Ty::TyParam`]): the resolver
/// reads the Kotlin type; erasure to a descriptor happens only at the emit boundary, inside the opaque
/// accessor [`LibraryCallable`]s.
#[derive(Clone, Debug)]
pub struct PropertyInfo {
    /// Declared Kotlin property name. Lookup spelling may be an import alias and accessor names are
    /// physical call targets, so neither can recover this identity after selection.
    pub name: String,
    pub kind: PropKind,
    /// The extension/member receiver type; `None` for a top-level property.
    pub receiver: Option<Ty>,
    /// The classifier this receiver-less property is named through (`C.name`): a Java static field,
    /// a companion `@JvmField`, a `companion { … }` block property or a written `companion val
    /// C.name`, published in `C`'s namespace; see [`FunctionInfo::associated_classifier`].
    pub associated_classifier: Option<TypeName>,
    /// Classifier whose lexical body owns access to this companion-block declaration.
    pub associated_access_owner: Option<TypeName>,
    /// Declared with companion syntax: a `companion { … }` block property or a written `companion
    /// val C.name` (kotlinc's `requiresCompanionBlockOrExtensionLf`). A Java static field or the
    /// static storage of a companion `@JvmField`, published in the same namespace, is not.
    pub companion_associated: bool,
    /// The property's own formal type parameters (`val <T> List<T>.foo`); empty for a plain property.
    pub formals: Vec<crate::types::TyParamName>,
    /// The property's declared type.
    pub ty: Ty,
    /// Number of leading context parameters in each accessor's parameter list.
    pub context_count: usize,
    /// Source names parallel to the context parameters, retained for diagnostics.
    pub context_param_names: Vec<String>,
    /// Typed semantic identities parallel to the context prefix. Providers publish these while
    /// declaration metadata is available; consumers must not classify context roles from names.
    pub context_parameter_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    /// The real getter — an opaque platform emit handle (the erased descriptor lives here).
    pub getter: LibraryCallable,
    /// The setter, present iff the property is a `var`.
    pub setter: Option<Box<LibraryCallable>>,
    /// The setter's own visibility. Accessors can differ, so property visibility cannot stand in for
    /// this fact.
    pub setter_visibility: Visibility,
    /// Source identity of an explicitly declared setter value parameter. `None` means the setter is
    /// implicit and its target backend must project the language-defined generated role.
    pub setter_parameter_name: Option<String>,
    /// `const val` — a compile-time constant whose value use sites inline.
    pub is_const: bool,
    /// Kotlin's compiler-known integer-coercion marker on this constant declaration. Providers
    /// normalize the resolved annotation identity here so a selected read never reopens source or
    /// stable declaration tables.
    pub implicit_integer_coercion: bool,
    /// Declaration-owned compile-time payload. Providers normalize source/classfile storage into
    /// this common semantic fact; a selected read consumes it without another field/classpath query.
    pub compile_time_constant: Option<LibraryConst>,
    /// Whether a read of this declaration is a constant-value expression for Kotlin metadata.
    /// Providers publish the semantic fact at their boundary; consumers must not rediscover it
    /// from an origin, owner, field shape, or spelling.
    pub metadata_constant_read: bool,
    /// The declaration remains available to override matching but is absent from ordinary property
    /// lookup because it is `@Deprecated(level = HIDDEN)`.
    pub deprecated_hidden: bool,
    /// Independent availability of the getter and setter after declaration annotations have been
    /// normalized. Setter presence remains represented by [`Self::setter`].
    pub accessor_availability: PropertyAccessorAvailability,
    /// The property cannot be overridden. Providers publish source modality rather than requiring
    /// override planning to infer it from an accessor or target representation.
    pub is_final: bool,
    /// The property's Kotlin visibility.
    pub visibility: Visibility,
    /// The declaring type's internal name — for the resolver's access check (`protected`/`private`).
    pub owner: TypeName,
    /// For an [`PropKind::Extension`] or [`PropKind::MemberExtension`], the receiver-MRO rung it was
    /// found at (0 = the receiver's own type); `0` for member/top-level. Mirrors
    /// [`FunctionInfo::receiver_rank`].
    pub receiver_rank: u32,
    /// Source declaration key for a property from the current compilation module.
    pub source_key: Option<(u32, u32)>,
    /// Stable declaration identity for a property from the current compilation. Checked FIR keeps
    /// this identity; parser-arena source keys remain transient resolver input only.
    pub stable_declaration: Option<crate::fir::DeclarationId>,
    /// Whether this normalized declaration participates in Kotlin source lookup. Compiler-owned
    /// capture storage can retain a stable declaration for signature/body handoff without becoming
    /// a source property. Consumers must use this fact directly instead of reopening its provider.
    pub source_visible: bool,
    /// Exact source callable implementing an accessor-derived read. Declared Kotlin properties use
    /// `stable_declaration`; a property synthesized from accessor conventions has no property
    /// declaration and therefore keeps the getter identity separately.
    pub getter_declaration: Option<crate::fir::DeclarationId>,
    /// Exact source callable implementing an accessor-derived write, when present. This must not be
    /// conflated with the property's declaration identity: checked FIR publishes it as a call.
    pub setter_declaration: Option<crate::fir::DeclarationId>,
    /// Exact AST-backed member property from the current compilation module.
    pub source_member: Option<SourceMember>,
    pub producer: PropertyProducer,
    /// Semantic repeat-read stability, normalized by the declaration provider.
    pub read_stability: PropertyReadStability,
    /// Whether the declaration stores a backing field of its own. A Java field a Kotlin property
    /// shadows clashes with it only then (KT-56386). Providers normalize this from the declaration.
    pub stores_backing_field: bool,
    /// See [`LibraryMember::return_value_status`]; `None` for a Java or current-module property.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
}

impl PropertyInfo {
    /// The getter's selected parameters in the coordinates of its generic signature: the
    /// extension receiver removed, the context prefix kept.
    pub fn semantic_getter_params(&self) -> Cow<'_, [Ty]> {
        drop_extension_receiver(
            &self.getter.params,
            self.kind == PropKind::Extension,
            self.context_count,
        )
    }

    /// Whether this declaration participates in property-read selection.
    pub fn readable(&self) -> bool {
        !self.deprecated_hidden && self.accessor_availability.getter
    }

    /// Whether this declaration participates in property-write selection. A visible `val` remains
    /// a candidate so the checker can report reassignment and stop the scope tower; a `var` whose
    /// setter is HIDDEN is absent and permits a farther declaration to win.
    pub fn write_selectable(&self) -> bool {
        !self.deprecated_hidden && (self.setter.is_none() || self.accessor_availability.setter)
    }
}

/// ALL properties of one name applicable to an access — members AND extensions AND top-level, in one
/// query, each tagged with its [`PropKind`]. The property analogue of [`FunctionSet`].
#[derive(Clone, Default)]
pub struct PropertySet {
    pub overloads: Vec<PropertyInfo>,
}

/// The callable half of a [`ResolvedSymbols`].
#[derive(Clone, Default)]
pub enum Callables {
    #[default]
    None,
    Functions(FunctionSet),
    Properties(PropertySet),
    Both {
        functions: FunctionSet,
        properties: PropertySet,
    },
}

impl Callables {
    pub fn from_parts(functions: FunctionSet, properties: PropertySet) -> Self {
        match (
            functions.overloads.is_empty(),
            properties.overloads.is_empty(),
        ) {
            (true, true) => Self::None,
            (false, true) => Self::Functions(functions),
            (true, false) => Self::Properties(properties),
            (false, false) => Self::Both {
                functions,
                properties,
            },
        }
    }

    pub fn into_parts(self) -> (FunctionSet, PropertySet) {
        match self {
            Self::None => (FunctionSet::default(), PropertySet::default()),
            Self::Functions(functions) => (functions, PropertySet::default()),
            Self::Properties(properties) => (FunctionSet::default(), properties),
            Self::Both {
                functions,
                properties,
            } => (functions, properties),
        }
    }

    pub fn functions(&self) -> &[FunctionInfo] {
        match self {
            Self::Functions(functions) | Self::Both { functions, .. } => &functions.overloads,
            Self::None | Self::Properties(_) => &[],
        }
    }

    pub fn properties(&self) -> &[PropertyInfo] {
        match self {
            Self::Properties(properties) | Self::Both { properties, .. } => &properties.overloads,
            Self::None | Self::Functions(_) => &[],
        }
    }
}

/// What a fully-qualified name resolves to in a [`crate::symbol_source::SymbolSource`] — the
/// platform-neutral namespace record (the spec's top-level memo value). Kotlin has TWO namespaces
/// (classifier vs callable) and one name can occupy both at once, so this is a RECORD: the `classifier`
/// (at most one) AND the `callables`. The resolver forms candidate FQNs from the import scope, queries
/// `resolve_symbols` per fqn, and selects by syntactic position (type → classifier; call → callables ∪
/// the classifier's constructors, then property-`invoke` fallback; value → property / object).
#[derive(Clone, Default)]
pub struct ResolvedSymbols {
    /// Resolved classifier identity. This is carried by the record instead of reconstructed from the
    /// queried spelling: a lexical scope may expose `Local` whose declaration identity is
    /// `pkg/Owner$Local`, and a typealias spelling denotes its target. Providers and scopes therefore
    /// return exactly the same record and the selection loop does not need an origin-specific branch.
    pub classifier_name: Option<TypeName>,
    /// Exact declaration that supplied `classifier_name`, including a typealias's already-decoded
    /// expansion. Providers record whether the declaration was ordinary or an alias; consumers do
    /// not infer that semantic fact from identity equality or perform another lookup after
    /// selection.
    pub classifier_declaration: Option<ClassifierDeclaration>,
    /// Shared with the type-name memo, so cloning a record never deep-clones the classifier.
    pub classifier: Option<std::sync::Arc<LibraryType>>,
    /// The winning classifier was declared in a `.kotlin_builtins` fragment.
    ///
    /// This is part of the classifier facet. A composite keeps the flag of the child that supplied
    /// the classifier; a later child's builtins declaration does not mark an earlier one.
    pub builtin_classifier: bool,
    pub callables: Callables,
    /// A declaration that is importable but has no classifier or callable candidate, such as a
    /// primitive typealias or enum entry.
    pub importable_declaration: bool,
}

impl ResolvedSymbols {
    /// Nothing resolves this name (both namespaces empty).
    pub fn is_empty(&self) -> bool {
        self.classifier_name.is_none()
            && self.classifier.is_none()
            && matches!(self.callables, Callables::None)
            && !self.importable_declaration
    }
}

/// The shape of a library type: enough for the front end to resolve member accesses against it
/// (publicness, kind, supertypes, constructors, instance members, and companion members) without
/// knowing the target ABI.
#[derive(Clone)]
pub struct LibraryType {
    /// Exact KLIB declaration identity, published by the selected classifier provider.
    pub klib_identity: Option<KlibClassIdentity>,
    /// Authenticated platform-runtime storage, independently of any selected constructor.
    pub runtime_exception: Option<RuntimeExceptionLayout>,
    /// Exact lexical declaration ownership, independent of captured outer instances. `None` is
    /// unavailable evidence; a recorded top-level declaration is an authoritative negative owner.
    pub declaration_name: Option<crate::types::ClassifierDeclarationName>,
    pub access: ClassifierAccess,
    /// This classifier is a KOTLIN declaration: a current-module class, or a classpath class whose
    /// class file carries `@Metadata`. A Java classifier (no metadata) is `false`. `-jvm-default`
    /// compatibility emission reads this: a Kotlin interface's concrete member participates in the
    /// default-method compatibility surface (bridges/forwarders), while a JAVA default method never
    /// does — kotlinc emits no forwarder for `java.util.function.Function.andThen`.
    pub is_kotlin: bool,
    /// A Kotlin `data class`, from its declaration or its metadata `IS_DATA` flag.
    pub is_data: bool,
    /// Source file that declares this classifier in the current compilation module. Dependency and
    /// platform classifiers leave it unset. Core accessibility uses this for top-level `private`.
    pub source_file: Option<u32>,
    /// Stable current-module declaration identity. Dependency classifiers leave this absent.
    pub stable_declaration: Option<crate::fir::DeclarationId>,
    /// True when this classifier is structurally declared inside another classifier. Core inherited
    /// nested-class lookup uses this instead of asking a provider to repeat the lookup policy.
    pub is_nested: bool,
    /// Enclosing instance captured by an `inner` classifier. A plain nested classifier has
    /// `is_nested = true` and no outer instance; constructor-reference shape prepends this type only
    /// when the declaration actually captures it.
    pub outer_instance: Option<TypeName>,
    /// The declaration kind (class / interface / annotation / object). One field instead of parallel
    /// booleans — read it through the `is_*` accessors, which encode the JVM reality that an annotation
    /// is also an interface.
    pub kind: TypeKind,
    /// Modality and construction facts of this declaration.
    pub inheritance: ClassifierInheritance,
    /// Internal names of the superclass + implemented interfaces (for the inherited-member walk).
    pub supertypes: TypeNameList,
    /// Direct supertype signatures with the classifier's own type parameters still symbolic. Core
    /// substitutes an applied receiver into these templates before its single hierarchy BFS.
    pub supertype_templates: Vec<Ty>,
    pub constructors: Vec<LibraryMember>,
    /// Physical names that block an inherited Kotlin property without denoting one themselves,
    /// such as a private or static Java field.
    pub hidden_member_properties: HashSet<String>,
    /// Provider-recorded hidden-deprecated names. They remain rejection facts, never candidates.
    pub hidden_deprecated_callables: HashSet<String>,
    /// Exact source-level callable/property declarations keyed by source name. Providers populate this
    /// once with the classifier signature; core applies receiver type arguments and walks inheritance.
    pub declared_callables: HashMap<String, Callables>,
    /// Source order for [`Self::declared_callables`], used where interface delegation or metadata
    /// emission materializes the full declaration surface.
    pub declared_callable_order: Vec<String>,
    /// Stored flat instance-member records (member functions and property accessors). Read the
    /// complete flat view through [`Self::member_records`]: with
    /// [`Self::methods_as_declarations`], ordinary methods are not stored here.
    pub members: Vec<LibraryMember>,
    /// This record publishes each ordinary member function once, as its
    /// [`Self::declared_callables`] declaration, and [`Self::members`] holds only the records that
    /// have no such declaration (member extensions). The flat record of a method is projected from
    /// its declaration on demand instead of being kept as a second copy.
    pub methods_as_declarations: bool,
    /// Companion-object members — accessed as `Type.member(…)` (the JVM realizes these as statics).
    pub companion: Vec<LibraryMember>,
    /// Compile-time constants declared by this classifier. For `Int.Companion.MAX_VALUE`, this map is
    /// on the `Int.Companion` classifier; the outer classifier merely points at that companion.
    pub constants: HashMap<String, LibraryConst>,
    /// Whether this declaration permits SAM conversion. Java interfaces are structurally eligible;
    /// Kotlin interfaces require the `fun interface` declaration bit. Core selects the single
    /// abstract method from direct members and applied supertypes.
    pub sam_eligible: bool,
    /// Function signature implemented by values of this classifier. This is classifier metadata, not
    /// a convention inferred from its name; core substitutes the classifier's applied type arguments.
    pub callable_signature: Option<Ty>,
    /// Complete set of directly declared function-supertype shapes. Most classifiers have zero or
    /// one; intersection classifiers may implement several arities simultaneously.
    pub callable_signatures: Vec<Ty>,
    /// The Kotlin qualified name with every boundary dotted (`lib.Outer.Nested`), from a dependency's
    /// `@Metadata`. `None` for a Java classifier and wherever the provider does not record it.
    pub qualified_name: Option<Box<str>>,
    /// The companion-object INSTANCE, if this class has one: `(field_name, companion_type_internal)`.
    /// A Kotlin `class C { companion object [Name] }` compiles to a `public static final C$Name`
    /// field on `C` (default name `Companion`, e.g. `Json.Default: Json$Default`). A bare reference to
    /// `C` in value position is that companion instance — `getstatic C.field:LcompanionType;`. Lets the
    /// resolver resolve `Json.encodeToString(…)` (an instance method on the companion's type).
    pub companion_object: Option<(String, TypeName)>,
    /// For a classpath `@JvmInline value class`, the erased underlying type it represents on the JVM
    /// (`UInt` → `Int`, `Result` → `Any`); `None` for an ordinary class. The JVM backend erases the value
    /// class to this everywhere (like a user value class), reproducing kotlinc's unboxed representation.
    pub value_underlying: Option<Ty>,
    /// A value class's sole underlying property and its declared type over the class's own type
    /// parameters. Kept beside its underlying type because together they are the complete semantic
    /// value-class shape used by the JVM representation pass.
    pub value_declaration: Option<crate::types::DeclaredValueClass>,
    /// When this name is a `typealias`, the target internal it expands to (`kotlin/collections/ArrayList`
    /// → `java/util/ArrayList`); `None` for a real type. Name resolution records the target, so an alias
    /// resolves to the underlying type with no separate alias query.
    pub alias_target: Option<TypeName>,
    /// The type's own formal type parameters, in declaration order (`Pair` → `["A", "B"]`); empty for a
    /// non-generic type. With the constructors' [`LibraryMember::generic_sig`], lets a caller infer a
    /// construction's type arguments by unifying the ctor's generic parameter signatures against the
    /// actual argument types.
    pub type_parameters: TypeParameters<Vec<Vec<Ty>>>,
    /// Number of leading entries in [`Self::type_parameters`] declared by this classifier itself.
    /// Remaining entries are lexically captured from enclosing declarations. This is required for
    /// source-level inner/local generic substitution and is independent of backend representation.
    pub own_type_parameter_count: usize,
    /// Declared upper bounds parallel to [`Self::type_params`]. Star projections are expanded from
    /// this classifier metadata (`Box<*>` for `Box<T : CharSequence>` reads as the bound), never from
    /// a provider-specific query or an unconditional `Any?` fallback.
    /// The direct subclasses (JVM internal names) of a `sealed` type, from its `@Metadata`; empty for a
    /// non-sealed type. Lets an exhaustive `when` over a classpath sealed subject be proven exhaustive.
    pub sealed_subclasses: TypeNameList,
    /// The enum entry names this type declares (`Kind` → `["PENDING", "DONE"]`); empty for a non-enum.
    /// Lets `EnumName.ENTRY` resolve for a classpath enum as it does for a source enum.
    pub enum_entries: Vec<String>,
    /// Exact physical realization of Kotlin's synthetic `EnumType.entries` property, when this symbol
    /// provider exposes a direct accessor. This is deliberately separate from [`Self::companion`]:
    /// the accessor is not a source-callable `getEntries()` function, and keeping a dedicated fact
    /// prevents consumers from rediscovering it by provider-specific names or descriptors.
    pub enum_entries_accessor: Option<LibraryMember>,
    /// Provider-normalized named application parameter lists. Constructor declarations use
    /// [`ParamList::annotation`] = `None`; a declaration format without a constructor can publish
    /// its annotation element list with the application policy attached.
    pub named_parameter_lists: Vec<ParamList>,
    /// Resolved annotations applied to this classifier. Providers normalize classfile or source
    /// representations into this common semantic shape at their boundary.
    pub annotations: Vec<crate::types::ResolvedAnnotation>,
    /// For a classpath annotation type: the `java.lang.annotation.RetentionPolicy` constant name of its
    /// `@Retention` (`"RUNTIME"` / `"CLASS"` / `"SOURCE"`), or `None` if absent. Drives whether a use of
    /// the annotation is emitted `RuntimeVisibleAnnotations` (RUNTIME) / `RuntimeInvisibleAnnotations`
    /// (CLASS = Kotlin BINARY) / dropped (SOURCE).
    pub retention: Option<String>,
    /// For a classpath annotation type: where an application written with NO use-site prefix may
    /// land, normalized from the declaration's `@Target` at the provider boundary. `None` for a
    /// non-annotation type. A Java `@interface` can never target a Kotlin PROPERTY, which is the
    /// distinction this carries and a raw target-name list would not.
    pub annotation_targets: Option<crate::types::AnnotationTargets>,
    /// The collection classifier this declaration is one face of, as the platform's builtin class
    /// map pairs them. Published by the provider that owns that map; `None` for every other
    /// classifier.
    pub mapped_collection: Option<crate::types::MappedCollection>,
    /// This classifier is a Kotlin builtin declaration that the platform realizes by a distinct
    /// class (`kotlin/collections/List` by `java/util/List`), as the platform's builtin class map
    /// pairs them. It is a Kotlin declaration although its class carries no Kotlin metadata.
    /// Published by the provider that owns that map; `false` for every other classifier,
    /// including a platform class that merely shares a builtin's package.
    pub mapped_builtin: bool,
    /// For an annotation classifier: each element that declares a default, as the provider's
    /// declaration format records it. A module annotation publishes none; its defaults are
    /// checked default expressions.
    pub annotation_element_defaults: Vec<(Box<str>, AnnotationElementDefault)>,
    /// A dependency classifier's deprecation in effect, with the SYMBOL rendering a use's diagnostic
    /// names. A source classifier leaves it unset: its checked annotations state it.
    pub deprecation: Option<std::sync::Arc<crate::types::DeprecatedDeclaration>>,
}

impl std::ops::Deref for LibraryType {
    type Target = TypeParameters<Vec<Vec<Ty>>>;

    fn deref(&self) -> &Self::Target {
        &self.type_parameters
    }
}

impl LibraryType {
    /// Publish one direct callable family while preserving the provider's authoritative declaration
    /// order. Providers call this while decoding source/class metadata; consumers must never derive
    /// the order from the hash table or from callable identities.
    pub(crate) fn insert_declared_callables(
        &mut self,
        name: String,
        callables: Callables,
    ) -> Option<Callables> {
        if !self.declared_callables.contains_key(&name) {
            self.declared_callable_order.push(name.clone());
        }
        self.declared_callables.insert(name, callables)
    }

    pub fn type_params(&self) -> &Vec<String> {
        &self.type_parameters.type_params
    }

    /// `classifier`, this declaration, applied to its own formals, each bounded by its first
    /// declared bound (`kotlin.Any?` when it declares none): the root its members are declared
    /// against.
    pub fn declared_self_type(&self, classifier: crate::types::TypeName) -> Ty {
        let arguments = self
            .type_params()
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                Ty::ty_param(
                    parameter,
                    self.type_param_bounds()
                        .get(index)
                        .and_then(|bounds| bounds.first())
                        .copied()
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
                )
            })
            .collect::<Vec<_>>();
        Ty::obj_args_name(classifier, &arguments)
    }

    pub fn type_param_bounds(&self) -> &Vec<Vec<Ty>> {
        &self.type_parameters.type_param_bounds
    }

    pub fn type_param_variances(&self) -> &Vec<TypeVariance> {
        &self.type_parameters.type_param_variances
    }
}

impl LibraryType {
    /// Whether this declaration is one of Kotlin's function-type classifier representations.
    ///
    /// A nominal callable object may also expose `invoke` and therefore have a
    /// `callable_signature` (`KProperty0<R>` is a common example). It remains nominal. Actual
    /// function classifiers are distinguished by their direct semantic `kotlin.Function`
    /// supertype; subclasses that merely implement a function interface do not acquire this fact.
    pub fn represents_function_type(&self) -> bool {
        self.callable_signature.is_some()
            && self
                .supertypes
                .contains_name(crate::types::type_name("kotlin/Function"))
    }

    /// A declaration header used before a provider has constructed the full classifier signature.
    /// It commits only classifier existence; later phases replace it with their ordinary immutable
    /// record. Keeping even this bootstrap fact in the classifier API avoids a parallel existence
    /// query whose answer could disagree with the record.
    pub fn declaration_header() -> Self {
        Self {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            // The header commits existence only; the provider's full record supplies the real
            // declaration facts, this one included.
            is_kotlin: false,
            is_data: false,
            access: ClassifierAccess::Public,
            source_file: None,
            stable_declaration: None,
            is_nested: false,
            outer_instance: None,
            kind: TypeKind::Class,
            inheritance: Default::default(),
            supertypes: TypeNameList::new(),
            supertype_templates: Vec::new(),
            constructors: Vec::new(),
            hidden_member_properties: HashSet::default(),
            hidden_deprecated_callables: HashSet::default(),
            declared_callables: HashMap::default(),
            declared_callable_order: Vec::new(),
            members: Vec::new(),
            methods_as_declarations: false,
            companion: Vec::new(),
            constants: HashMap::default(),
            sam_eligible: false,
            callable_signature: None,
            callable_signatures: Vec::new(),
            companion_object: None,
            qualified_name: None,
            value_underlying: None,
            value_declaration: None,
            alias_target: None,
            type_parameters: crate::types::TypeParameters::default(),
            own_type_parameter_count: 0,
            sealed_subclasses: TypeNameList::new(),
            enum_entries: Vec::new(),
            enum_entries_accessor: None,
            named_parameter_lists: Vec::new(),
            annotations: Vec::new(),
            retention: None,
            annotation_targets: None,
            mapped_collection: None,
            mapped_builtin: false,
            annotation_element_defaults: Vec::new(),
            deprecation: None,
        }
    }

    pub fn is_public(&self) -> bool {
        self.access == ClassifierAccess::Public
    }
    pub fn is_interface(&self) -> bool {
        matches!(self.kind, TypeKind::Interface | TypeKind::Annotation)
    }
    pub fn is_annotation(&self) -> bool {
        self.kind == TypeKind::Annotation
    }
    pub fn is_object(&self) -> bool {
        self.kind == TypeKind::Object
    }
    pub fn is_enum(&self) -> bool {
        self.kind == TypeKind::Enum
    }

    pub fn is_abstract(&self) -> bool {
        self.inheritance.is_abstract
    }

    pub fn is_final(&self) -> bool {
        !self.is_interface() && !self.inheritance.is_extensible
    }

    pub fn is_fun_interface(&self) -> bool {
        self.sam_eligible
    }

    /// Classifier-callable overloads visible as `Type.name(...)`. Besides declarations supplied by
    /// the symbol source, every concrete enum receives Kotlin's two implicit functions. Keeping the
    /// contribution here makes module and dependency classifiers expose one structure and keeps the
    /// resolver out of language-declaration synthesis.
    pub fn classifier_callables(&self, owner: TypeName) -> Vec<LibraryMember> {
        let mut callables = self.companion.clone();
        if !self.is_enum() {
            return callables;
        }

        let mut values = LibraryMember::new(
            "values".to_string(),
            Vec::new(),
            Ty::array(Ty::obj_name(owner)),
            String::new(),
        );
        values.owner = Some(owner);
        values.implicit_classifier_callable = Some(ImplicitClassifierCallable::EnumValues);

        let mut value_of = LibraryMember::new(
            "valueOf".to_string(),
            vec![Ty::String],
            Ty::obj_name(owner),
            String::new(),
        );
        value_of.owner = Some(owner);
        value_of.implicit_classifier_callable = Some(ImplicitClassifierCallable::EnumValueOf);

        for implicit in [values, value_of] {
            if let Some(physical) = callables.iter_mut().find(|member| {
                member.name == implicit.name
                    && member.params == implicit.params
                    && member.ret == implicit.ret
            }) {
                physical.implicit_classifier_callable = implicit.implicit_classifier_callable;
            } else {
                callables.push(implicit);
            }
        }
        callables
    }

    /// Language-defined properties visible on the classifier itself. These are deliberately not
    /// inserted into instance or companion members: `EnumType.entries` has a classifier receiver,
    /// and `EnumType::entries` is consequently a bound zero-argument property reference.
    pub fn classifier_property(&self, owner: TypeName, name: &str) -> Option<ClassifierProperty> {
        (self.is_enum() && name == "entries").then(|| ClassifierProperty {
            operation: ImplicitClassifierProperty::EnumEntries,
            ty: Ty::obj_args("kotlin/enums/EnumEntries", &[Ty::obj_name(owner)]),
            getter: self.enum_entries_accessor.clone(),
        })
    }

    /// Whether an enum entry named `name` is declared on this type — lets `EnumName.ENTRY` resolve.
    pub fn is_enum_entry(&self, name: &str) -> bool {
        self.enum_entries.iter().any(|e| e == name)
    }

    /// Constructor source parameter names/default flags for a named call with `min_arity` supplied args.
    pub fn constructor_named_params(&self, min_arity: usize) -> Option<ParamList> {
        self.named_parameter_lists
            .iter()
            .find(|params| {
                params.annotation.is_none()
                    && params.names.len() >= min_arity
                    && params.names.len() == params.defaults.len()
                    && (params.types.is_empty() || params.names.len() == params.types.len())
                    && !params.names.iter().any(String::is_empty)
            })
            .cloned()
    }
}

/// A library field's compile-time constant.
#[derive(Clone, Debug, PartialEq)]
pub enum LibConst {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    /// A platform-neutral Kotlin string constant. The semantic library boundary carries UTF-16
    /// units so a classpath provider cannot corrupt values that Rust `String` cannot represent.
    Str(crate::kt_string::KtString),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryConst {
    pub ty: Ty,
    pub value: LibConst,
}

/// A symbol source with no external libraries — compiling a self-contained source set with no
/// classpath. Kotlin's language-level builtin classifiers still exist: this provider publishes their
/// common hierarchy and `Any` declarations so the resolver never needs a builtin-name fallback.
pub struct EmptySymbolSource;

impl crate::types::ClassifierFactSource for EmptySymbolSource {
    fn classifier_annotations(
        &self,
        _classifier: TypeName,
    ) -> Option<Vec<crate::types::ResolvedAnnotation>> {
        None
    }
}

impl SemanticPlatform for EmptySymbolSource {
    fn function_type(&self, arity: usize) -> Option<Ty> {
        Some(function_classifiers::function_type(arity))
    }

    fn property_reference_type(&self, arity: usize, mutable: bool, args: &[Ty]) -> Option<Ty> {
        function_classifiers::property_reference_type(arity, mutable, args)
    }

    fn function_reference_type(&self, function: Ty) -> Option<Ty> {
        function_classifiers::function_reference_type(function)
    }
}

#[cfg(test)]
mod tests {

    /// The core provider publishes real declarations, so each one it publishes carries an identity
    /// that the same provider answers for at the backend boundary, as any dependency provider does.
    #[test]
    fn core_declarations_carry_identities_their_provider_answers() {
        let source: &dyn crate::symbol_source::SymbolSource = &super::EmptySymbolSource;
        let array = source
            .classifier(crate::types::type_name("kotlin/IntArray"))
            .expect("IntArray is a core classifier");
        let size = array
            .declared_callables
            .get("size")
            .expect("IntArray declares size")
            .clone()
            .into_parts()
            .1
            .overloads;
        let [size] = size.as_slice() else {
            panic!("IntArray declares one size property");
        };
        let property = size
            .getter
            .external_property_identity
            .expect("the core size property is identified");
        let getter = size
            .getter
            .external_identity
            .expect("the core size getter is identified");
        let published = source
            .external_property(property)
            .expect("the core provider answers for its property identity");
        assert_eq!(published.name, "size");
        assert_eq!(published.getter, getter);
        assert_eq!(published.setter, None);
        let realization = source
            .external_callable(getter)
            .expect("the core provider answers for its getter identity");
        assert_eq!(realization.kind, super::ExternalCallableKind::Member);
        assert_eq!(
            realization.declaration_owner,
            Some(crate::types::SemanticCallableOwner::Classifier(
                crate::types::type_name("kotlin/IntArray")
            ))
        );
        assert_eq!(realization.callable.external_identity, Some(getter));
        // The realization the provider answers with is the declaration it published.
        assert_eq!(
            realization.callable.declaration_owner,
            size.getter.declaration_owner
        );
        assert_eq!(
            realization.callable.external_property_identity,
            Some(property),
            "the getter's realization names the property it belongs to"
        );

        let again = source
            .classifier(crate::types::type_name("kotlin/IntArray"))
            .expect("IntArray is a core classifier");
        let again = again
            .declared_callables
            .get("size")
            .unwrap()
            .clone()
            .into_parts()
            .1;
        assert_eq!(
            again.overloads[0].getter.external_identity,
            Some(getter),
            "a declaration keeps its identity across provider queries"
        );
    }
    use super::{
        map_call_args, AnnotationApplication, AnnotationParameterPolicy,
        AnnotationPositionalPolicy, CallSig, InlineKind, ParamList, TypeKind, Visibility,
    };
    use crate::fx_hash::HashSet;
    use crate::types::Ty;

    #[test]
    fn empty_platform_publishes_the_implicit_enum_supertype_declaration() {
        let classifier = crate::symbol_source::SymbolSource::classifier(
            &super::EmptySymbolSource,
            crate::types::type_name("kotlin/Enum"),
        )
        .expect("Enum is a core classifier even without a target classpath");
        assert_eq!(classifier.type_params(), &["E"]);
        assert_eq!(
            classifier.type_param_variances(),
            &[crate::types::TypeVariance::Invariant]
        );
    }

    #[test]
    fn empty_platform_publishes_the_suppress_annotation_application_shape() {
        let classifier = crate::symbol_source::SymbolSource::classifier(
            &super::EmptySymbolSource,
            crate::types::type_name("kotlin/Suppress"),
        )
        .expect("Suppress is a language builtin even without a target classpath");
        let application = classifier
            .annotation_application()
            .expect("Suppress must have its declaration-owned application shape");
        assert_eq!(application.parameters.names, ["names"]);
        assert_eq!(application.parameters.vararg, Some(0));
        assert_eq!(classifier.retention.as_deref(), Some("SOURCE"));
    }

    #[test]
    fn visibility_from_metadata_maps_the_kotlin_enum() {
        // kotlin-metadata Flags.VISIBILITY order: INTERNAL=0, PRIVATE=1, PROTECTED=2, PUBLIC=3,
        // PRIVATE_TO_THIS=4, LOCAL=5. Everything past PUBLIC folds conservatively to Private.
        assert_eq!(Visibility::from_metadata(0), Visibility::Internal);
        assert_eq!(Visibility::from_metadata(1), Visibility::Private);
        assert_eq!(Visibility::from_metadata(2), Visibility::Protected);
        assert_eq!(Visibility::from_metadata(3), Visibility::Public);
        assert_eq!(Visibility::from_metadata(4), Visibility::Private); // PRIVATE_TO_THIS
        assert_eq!(Visibility::from_metadata(5), Visibility::Private); // LOCAL → never widens
    }

    #[test]
    fn visibility_is_public_matches_the_old_bool() {
        // The pre-context filters used `is_public`; only Public satisfies it.
        assert!(Visibility::Public.is_public());
        assert!(!Visibility::Internal.is_public());
        assert!(!Visibility::Protected.is_public());
        assert!(!Visibility::Private.is_public());
        // `from_public` round-trips the coarse bool (protected can't occur on its callers).
        assert!(Visibility::from_public(true).is_public());
        assert!(!Visibility::from_public(false).is_public());
    }

    #[test]
    fn inline_kind_from_flags_collapses_the_pair() {
        // (inline, must_inline) → the single ordered state.
        assert_eq!(InlineKind::from_flags(false, false), InlineKind::None);
        assert_eq!(InlineKind::from_flags(true, false), InlineKind::CanInline);
        assert_eq!(InlineKind::from_flags(true, true), InlineKind::MustInline);
        // `must_inline` wins even when the metadata `inline` bit read back false (a `@JvmName`-mangled
        // private `@InlineOnly` callee): it must still be spliced.
        assert_eq!(InlineKind::from_flags(false, true), InlineKind::MustInline);
    }

    #[test]
    fn inline_kind_accessors_match_the_old_bools() {
        // `can_inline()` == old `inline || must_inline`; `must_inline()` == old `must_inline`.
        assert!(!InlineKind::None.can_inline());
        assert!(!InlineKind::None.must_inline());
        assert!(InlineKind::CanInline.can_inline());
        assert!(!InlineKind::CanInline.must_inline());
        assert!(InlineKind::MustInline.can_inline());
        assert!(InlineKind::MustInline.must_inline());
    }

    #[test]
    fn inline_kind_default_is_none() {
        assert_eq!(InlineKind::default(), InlineKind::None);
    }

    fn ty_with<F: FnOnce(&mut super::LibraryType)>(f: F) -> super::LibraryType {
        let mut t = super::LibraryType {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            is_kotlin: true,
            is_data: false,
            access: super::ClassifierAccess::Public,
            source_file: None,
            stable_declaration: None,
            is_nested: false,
            outer_instance: None,
            kind: super::TypeKind::Class,
            inheritance: Default::default(),
            supertypes: crate::types::TypeNameList::new(),
            supertype_templates: Vec::new(),
            constructors: vec![],
            hidden_member_properties: HashSet::default(),
            hidden_deprecated_callables: HashSet::default(),
            declared_callables: crate::fx_hash::HashMap::default(),
            declared_callable_order: Vec::new(),
            members: vec![],
            methods_as_declarations: false,
            companion: vec![],
            constants: crate::fx_hash::HashMap::default(),
            sam_eligible: false,
            callable_signature: None,
            callable_signatures: Vec::new(),
            companion_object: None,
            qualified_name: None,
            value_underlying: None,
            value_declaration: None,
            alias_target: None,
            type_parameters: crate::types::TypeParameters::default(),
            own_type_parameter_count: 0,
            sealed_subclasses: crate::types::TypeNameList::new(),
            enum_entries: vec![],
            enum_entries_accessor: None,
            named_parameter_lists: vec![],
            annotations: Vec::new(),
            retention: None,
            annotation_targets: None,
            mapped_collection: None,
            mapped_builtin: false,
            annotation_element_defaults: Vec::new(),
            deprecation: None,
        };
        f(&mut t);
        t
    }

    #[test]
    fn library_type_is_enum_entry_reads_the_entries() {
        let t = ty_with(|t| t.enum_entries = vec!["PENDING".into(), "DONE".into()]);
        assert!(t.is_enum_entry("PENDING"));
        assert!(t.is_enum_entry("DONE"));
        assert!(!t.is_enum_entry("MISSING"));
        assert!(!ty_with(|_| {}).is_enum_entry("PENDING"));
    }

    #[test]
    fn library_type_constructor_named_params_picks_long_enough_and_valid() {
        let expected = ParamList {
            visibility: Visibility::Public,
            names: vec!["host".into(), "port".into()],
            defaults: vec![false, true].into(),
            types: Vec::new(),
            recv_fun: vec![false, false].into(),
            vararg: None,
            annotation: None,
        };
        let t = ty_with(|t| {
            t.named_parameter_lists = vec![expected.clone()];
        });
        assert_eq!(t.constructor_named_params(1), Some(expected));
        assert!(t.constructor_named_params(3).is_none());

        let bad = ty_with(|t| {
            t.named_parameter_lists = vec![ParamList {
                visibility: Visibility::Public,
                names: vec!["".into()],
                defaults: vec![false].into(),
                types: Vec::new(),
                recv_fun: vec![false].into(),
                vararg: None,
                annotation: None,
            }];
        });
        assert!(bad.constructor_named_params(0).is_none());
    }

    #[test]
    fn normalized_annotation_parameters_never_become_a_constructor() {
        let policy = AnnotationParameterPolicy {
            positional: AnnotationPositionalPolicy::NamedOnly,
            materialize_omitted_vararg: false,
        };
        let parameters = ParamList {
            visibility: Visibility::Public,
            names: vec!["text".into()],
            defaults: vec![false].into(),
            types: vec![Ty::String],
            recv_fun: vec![false].into(),
            vararg: None,
            annotation: Some(policy),
        };
        let annotation = ty_with(|ty| {
            ty.kind = TypeKind::Annotation;
            ty.named_parameter_lists = vec![parameters.clone()];
        });
        assert!(annotation.constructor_named_params(0).is_none());
        assert_eq!(
            annotation.annotation_application(),
            Some(AnnotationApplication { parameters, policy })
        );
    }

    #[test]
    fn metadata_call_signature_retains_vararg_position() {
        let signature = CallSig::metadata_member(
            3,
            ["first", "values", "tail"].map(str::to_string).to_vec(),
            vec![false; 3],
            Some(1),
        );

        assert!(signature.vararg);
        assert_eq!(signature.vararg_index, Some(1));
    }

    #[test]
    fn metadata_call_signature_retains_names_after_unnamed_context_receiver() {
        let signature = CallSig::metadata_member(
            3,
            vec![String::new(), "first".into(), "second".into()],
            vec![false; 3],
            None,
        );

        assert_eq!(signature.param_names, ["", "first", "second"]);
    }

    #[test]
    fn positional_argument_mapping_does_not_require_parameter_names() {
        let arguments = [7u8];

        assert_eq!(
            map_call_args(&arguments, None, &[], 1, 1, &[], None, false),
            Ok(vec![Some(arguments[0])])
        );
    }

    #[test]
    fn positional_values_after_a_matching_named_argument_stay_in_the_vararg() {
        let arguments = [10u8, 20, 30, 40];
        let names = [
            Some("first".to_string()),
            None,
            None,
            Some("tail".to_string()),
        ];
        let parameters = ["first", "values", "tail"].map(str::to_string);

        assert_eq!(
            map_call_args(
                &arguments,
                Some(&names),
                &parameters,
                parameters.len(),
                3,
                &[],
                Some(1),
                false,
            ),
            Ok(vec![Some(10), Some(20), Some(40)])
        );
    }

    #[test]
    fn semantic_platform_does_not_require_runtime_abi() {
        struct SemanticOnly;
        impl crate::symbol_source::SymbolSource for SemanticOnly {}
        impl super::SemanticPlatform for SemanticOnly {
            fn platform_default_import_packages(&self) -> &'static [&'static str] {
                &["kotlin"]
            }
        }

        let source: &dyn super::SemanticPlatform = &SemanticOnly;
        assert_eq!(source.platform_default_import_packages(), &["kotlin"]);
        assert_eq!(
            source.boxed_primitive(crate::types::Ty::obj("platform/Box")),
            None
        );
    }
}
