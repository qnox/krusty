//! krusty plugin API. See `docs/PLUGIN_API.md`.
//!
//! Kotlin extensions have different coupling to compiler internals, so krusty exposes separate
//! native-plugin and codegen-host APIs:
//!
//!   1. NATIVE IR PLUGINS ([`IrPlugin`]) — the in-process equivalent of Kotlin's FIR
//!      declaration/supertype generation + IR backend transforms (Compose, kotlinx.serialization).
//!      They run as compiler passes and can synthesize or mutate declarations. Reference impl:
//!      [`serialization`].
//!
//!   2. CODEGEN HOSTS — codegen-only annotation processors (KSP: Micronaut, Dagger, Room). They
//!      run in a JVM host that implements KSP's interfaces over the module's resolved declarations
//!      ([`crate::ksp_round`]), read that view, and emit new files.
//!
//! AST vs IR (see the doc): declaration/supertype generation belongs before type checking so
//! generated symbols resolve. Body and expression rewriting belongs at the IR level.

pub mod atomicfu;
pub mod class_metadata;
pub mod cli;
pub mod command_line;
pub mod compose;
mod convention;
pub mod deps;
pub(crate) mod implied_annotations;
pub mod module_functions;
pub mod parcelize;
pub mod plugin_order;
pub mod powerassert;
pub mod registry;
pub mod runtime_declarations;
pub mod serialization;

use crate::fx_hash::HashMap;
use crate::ir::{ClassId, IrFile};
use crate::types::{Ty, TyKind, TypeName};

/// A closed expression plan selected by a frontend plugin after ordinary name and overload
/// resolution. Core lowering either copies a plugin-owned operation payload into an
/// [`crate::ir::IrExpr::PluginPlaceholder`] (`Operation`), or directly materializes a
/// frontend-composed operand (`Synthesized`). This keeps plugin API recognition and target
/// realization out of the lowerer.
#[derive(Clone, Debug)]
pub enum PluginExpressionPlan {
    /// Lower the source expression into a plugin-owned placeholder operation over source and
    /// synthesized operands.
    Operation(PluginOperationPlan),
    /// Replace the source expression directly with a frontend-composed synthesized operand
    /// (such as a singleton accessor call or nested plugin operation), keeping the source
    /// expression's origin and checked type.
    Synthesized(PluginSynthesizedOperand),
}

/// Payload for a plugin-owned expression operation over source and synthesized operands.
#[derive(Clone, Debug)]
pub struct PluginOperationPlan {
    pub plugin: &'static str,
    pub operation: &'static str,
    pub data: Vec<TypeName>,
    /// Resolved semantic types required by the plugin operation. These cross checked FIR as types,
    /// not rendered names, so type arguments and nullability cannot be lost and reconstructed.
    pub types: Vec<Ty>,
    /// Use the resolver-selected implicit receiver for the call as the first operand. The stable
    /// receiver coordinate remains in `TypeInfo`; checked FIR materializes that exact selection.
    pub implicit_receiver: bool,
    /// Checker-selected source operands in target-parameter order with their selected parameter
    /// types. Lowering evaluates/coerces exactly this list and performs no argument remapping.
    pub operands: Vec<(crate::ast::ExprId, Ty)>,
    /// Operands the plugin composes from frontend-selected declarations rather than from source
    /// syntax. They follow `operands`, in order.
    pub synthesized: Vec<PluginSynthesizedOperand>,
}

/// A value a plugin plan composes without source syntax. Every callable it names was selected in
/// the frontend from a declaration's full semantic signature, so lowering realizes the exact
/// declaration and no later phase looks a member up by name.
#[derive(Clone, Debug)]
pub enum PluginSynthesizedOperand {
    /// A checker-selected call on a singleton receiver. The complete ordinary member-call result
    /// crosses this boundary; FIR publication must not reconstruct any target fact from the name.
    SingletonCall {
        call: FrontendResolvedSingletonCall,
        arguments: Vec<PluginSynthesizedOperand>,
    },
    /// A nested plugin operation over synthesized operands, specialized by the named plugin.
    Operation {
        plugin: &'static str,
        operation: &'static str,
        data: Vec<TypeName>,
        types: Vec<Ty>,
        result: Ty,
        operands: Vec<PluginSynthesizedOperand>,
    },
}

/// One ordinary member call selected by the frontend for a plugin-composed expression.
///
/// The receiver, declaration, specialized signature, capabilities, generic substitutions, and
/// positional argument mapping are all the result of the normal resolver/checker path. A plugin may
/// recognize the selected declaration's semantic shape, but cannot enumerate or choose candidates.
#[derive(Clone, Debug)]
pub struct FrontendResolvedSingletonCall {
    pub receiver: TypeName,
    pub selected: FrontendSelectedMemberCall,
    pub type_arguments: Vec<Option<Ty>>,
    pub type_argument_bounds: Vec<Vec<Ty>>,
    pub argument_parameters: Vec<u32>,
}

/// The closed semantic result of ordinary member-call selection that a plugin-composed operand
/// needs. This contract owns no candidate or resolver state: core projects the selected receiver,
/// declaration, specialized result, and suspension fact before the plugin sees it.
#[derive(Clone, Debug)]
pub struct FrontendSelectedMemberCall {
    pub receiver: Ty,
    /// Selected declaration payload, kept indirect so synthesized operand variants stay compact.
    pub member: Box<crate::libraries::LibraryMember>,
    pub ret: Ty,
    pub suspend: bool,
}

/// The sole semantic query available while a plugin composes a source-less call. Implementations
/// route it through ordinary member candidate collection, overload selection, generic inference,
/// argument mapping, and access checking.
pub trait FrontendCallResolver {
    fn resolve_singleton_member_call(
        &self,
        classifier: TypeName,
        name: &str,
        arguments: &[Ty],
        expected_result: Ty,
    ) -> Option<FrontendResolvedSingletonCall>;
}

/// One already-selected call projected into the plugin contract. Declaration identity, overload,
/// type arguments, and argument mapping are final; plugins may only attach an implementation plan.
#[derive(Clone, Debug)]
pub struct FrontendSelectedCall {
    pub expression: crate::ast::ExprId,
    /// Explicit source receiver and its final checked type. Plugins consume the parser coordinate
    /// while the bounded AST is live; checked FIR retains only the resulting operand.
    pub explicit_receiver: Option<(crate::ast::ExprId, Ty)>,
    /// Semantic type of the resolver-selected implicit receiver, when the call has no explicit
    /// source receiver. Its stable scope coordinate remains keyed by `expression` in `TypeInfo`.
    pub implicit_receiver: Option<Ty>,
    pub owner: TypeName,
    /// Declaring package of a top-level or package-level extension callable, target-neutrally
    /// without JVM file-facade class names; `None` for member and companion callables.
    pub top_level_package: Option<TypeName>,
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub generic_sig: Option<crate::libraries::GenericSig>,
    pub inline: crate::libraries::InlineKind,
    pub implementation: Option<crate::libraries::PluginExpressionDeclaration>,
    pub type_arguments: Vec<Option<Ty>>,
    pub argument_slots: Vec<Option<crate::ast::ExprId>>,
}

/// Read-only inputs for post-resolution plugin planning. Source calls and annotations are already
/// bound; the narrow resolver capability can only select an ordinary singleton member call whose
/// receiver, name, argument types, and expected result the plugin supplies.
pub struct FrontendExpressionContext<'a> {
    pub calls: Vec<FrontendSelectedCall>,
    /// Qualified annotation identities for source classifiers and dependency classifiers named by
    /// these calls.
    pub classifier_annotations: &'a dyn FrontendClassifierAnnotations,
    /// Absent only in isolated plugin-unit tests that do not compose calls.
    pub call_resolver: Option<&'a dyn FrontendCallResolver>,
}

/// The annotation identities of one classifier, answered per query. The frontend serves this from
/// its module index without materializing every source classifier for each planned body.
pub trait FrontendClassifierAnnotations {
    fn classifier_annotations(&self, classifier: TypeName) -> Option<&[TypeName]>;

    /// Whether `classifier` is annotated `annotation`, for a classifier that need not be one the
    /// planned calls name, such as the annotation class of one that is.
    fn is_annotated(&self, classifier: TypeName, annotation: TypeName) -> bool {
        self.classifier_annotations(classifier)
            .is_some_and(|annotations| annotations.contains(&annotation))
    }
}

/// An eagerly collected annotation table, keyed by classifier.
pub type ClassifierAnnotationMap = HashMap<TypeName, Vec<TypeName>>;

impl FrontendClassifierAnnotations for ClassifierAnnotationMap {
    fn classifier_annotations(&self, classifier: TypeName) -> Option<&[TypeName]> {
        self.get(&classifier).map(Vec::as_slice)
    }
}

impl FrontendExpressionContext<'_> {
    /// Whether `classifier` is annotated `annotation`, or one of its annotations implies it.
    pub(crate) fn has_classifier_annotation(
        &self,
        classifier: TypeName,
        annotation: TypeName,
        implications: &[implied_annotations::AnnotationImplication],
    ) -> bool {
        let Some(annotations) = self
            .classifier_annotations
            .classifier_annotations(classifier)
        else {
            return false;
        };
        let mut effective = annotations.to_vec();
        implied_annotations::append_implied(implications, &mut effective, |applied, marker| {
            self.classifier_annotations.is_annotated(applied, marker)
        });
        effective.contains(&annotation)
    }

    pub fn resolve_singleton_member_call(
        &self,
        classifier: TypeName,
        name: &str,
        arguments: &[Ty],
        expected_result: Ty,
    ) -> Option<FrontendResolvedSingletonCall> {
        self.call_resolver?.resolve_singleton_member_call(
            classifier,
            name,
            arguments,
            expected_result,
        )
    }
}

/// A callable declaration contributed by a compiler plugin before type checking. The frontend
/// publishes these through the same classifier member table as source declarations; resolution does
/// not know which plugin produced them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendCallable {
    pub owner: FrontendCallableOwner,
    pub name: String,
    pub params: Vec<Ty>,
    /// Canonical source-visible identities, exactly parallel to `params`.
    pub param_names: Vec<String>,
    pub ret: Ty,
    pub generic_sig: Option<crate::libraries::GenericSig>,
    pub plugin_expression: Option<crate::libraries::PluginExpressionDeclaration>,
    /// The declaration overrides a member of a supertype, as one written with `override` does:
    /// Parcelize's `writeToParcel` implements `Parcelable.writeToParcel`.
    pub is_override: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontendCallableOwner {
    Classifier,
    Companion,
}

/// The header facts of a source class: everything a plugin may read to decide which nested
/// classifiers it generates. The source type universe asks for those before any signature exists,
/// so a written `Owner.Generated` type binds to them like to a declared nested classifier.
#[derive(Clone, Copy)]
pub struct FrontendClassifierHeader<'a> {
    pub classifier: TypeName,
    pub companion: Option<TypeName>,
    pub kind: crate::libraries::TypeKind,
    pub is_sealed: bool,
    pub is_abstract: bool,
    pub annotations: &'a [TypeName],
    /// Resolved class-literal arguments grouped by the ordinal of the annotation occurrence.
    pub annotation_class_arguments: &'a [(u32, TypeName)],
}

/// The resolved source-class information available to frontend declaration generation.
pub struct FrontendClassContext<'a> {
    pub header: FrontendClassifierHeader<'a>,
    pub type_parameters: &'a crate::types::TypeParameters<Vec<Ty>>,
    /// The functions the class itself declares in source. A plugin that generates a member only
    /// where the class does not declare it reads its decision from here.
    pub declared_functions: &'a [FrontendDeclaredFunction],
}

/// A function a source class declares itself, as a frontend plugin sees it.
pub struct FrontendDeclaredFunction {
    pub name: String,
    /// The value parameter types, without receivers.
    pub params: Vec<Ty>,
}

/// A source class as a frontend plugin CHECKER sees it: the resolved identities of its
/// annotations and the declaration facts of its properties. The checker builds it while the class's
/// syntax is live, from the same checked annotation applications lowering consumes, so a plugin
/// never resolves a spelling and an alias names the class it aliases.
pub struct FrontendClassCheckContext<'a> {
    pub kind: crate::libraries::TypeKind,
    pub annotations: &'a [TypeName],
    /// The span of the class's name.
    pub name_span: crate::diag::Span,
    /// Explicit class-literal arguments grouped by the ordinal of the annotation occurrence, as in
    /// [`FrontendClassifierHeader::annotation_class_arguments`].
    pub annotation_class_arguments: &'a [(u32, TypeName)],
    /// The class's properties in declaration order: primary-constructor properties first, then
    /// the properties declared in its body.
    pub properties: &'a [FrontendPropertyFacts],
}

/// One property of a [`FrontendClassCheckContext`].
pub struct FrontendPropertyFacts {
    /// Resolved annotation identities, in source order.
    pub annotations: Vec<TypeName>,
    /// Resolved identities of the type-use annotations written anywhere in the declared type, in
    /// source order: `@RawValue` in `val items: List<@RawValue Any>`.
    pub type_annotations: Vec<TypeName>,
    /// Whether the property stores a value: not abstract, delegated or external, and either
    /// accessor-less or with a getter that reads `field`.
    pub has_backing_field: bool,
    /// An initializer, or a primary-constructor property's default value.
    pub has_initializer: bool,
    pub is_lateinit: bool,
    /// The whole declaration, modifiers and annotations included.
    pub declaration_span: crate::diag::Span,
}

/// A source class as the module's checked declarations describe it once Pass 1 has finished:
/// every file of the module can read what a plugin decides from it, so the decision is made once,
/// by the plugin, and later phases copy it rather than re-derive it.
pub struct FrontendDeclaredClass<'a> {
    pub kind: crate::libraries::TypeKind,
    /// A `value class`, which no subclass extends.
    pub is_value: bool,
    /// The checked applications of the class's annotations, with their folded named arguments.
    pub applied_annotations: &'a [crate::types::ResolvedAnnotation],
    /// The superclass as the class declares it, type arguments included; `None` for `Any`.
    pub superclass: Option<Ty>,
    /// The class's own properties in declaration order: primary-constructor properties first, then
    /// the properties declared in its body.
    pub properties: &'a [FrontendDeclaredProperty],
}

/// One property of a [`FrontendDeclaredClass`].
pub struct FrontendDeclaredProperty {
    pub name: Box<str>,
    /// The checked property type.
    pub ty: Ty,
    /// Resolved annotation identities on the property declaration.
    pub annotations: Box<[TypeName]>,
    /// Whether the property stores a value: a primary-constructor property, or a body property that
    /// is not abstract, delegated or external and either accessor-less or with a getter that
    /// reads `field` (or an initializer or explicit backing field).
    pub has_backing_field: bool,
    /// A primary-constructor property's default value, or a body property's initializer.
    pub has_default: bool,
    /// The written type carries a type-use annotation somewhere, or its spelling is not settled.
    pub type_annotated: bool,
}

/// An error a frontend plugin checker reports against a source declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendPluginDiagnostic {
    pub span: crate::diag::Span,
    pub message: String,
    /// The plugin does not implement the construct yet, as opposed to the source being invalid.
    pub refusal: bool,
}

impl FrontendPluginDiagnostic {
    /// The source is invalid under the plugin's rules, as kotlinc's plugin reports it.
    pub fn error(span: crate::diag::Span, message: String) -> Self {
        Self {
            span,
            message,
            refusal: false,
        }
    }

    /// The source is valid, but the plugin's native pass does not implement it yet.
    pub fn refusal(span: crate::diag::Span, message: String) -> Self {
        Self {
            span,
            message,
            refusal: true,
        }
    }
}

/// A source classifier as a plugin sees it when one of its annotations names a CLASS the plugin
/// constructs on the classifier's behalf (`@Serializable(with = X::class)`): its resolved
/// annotations with their entry spans, its checked applications, and the declaration facts of every
/// source class named by a class-valued argument. The plugin selects and validates the constructor
/// from these facts alone; it never resolves a spelling or scans a class itself.
pub struct FrontendNamedClassContext<'a> {
    /// Resolved annotation identities with the span of each source annotation entry (`@` included).
    pub annotations: &'a [(TypeName, crate::diag::Span)],
    /// The checked applications of those annotations, with their folded named arguments.
    pub applied_annotations: &'a [crate::types::ResolvedAnnotation],
    /// The classifier's own type-parameter count.
    pub type_parameter_count: usize,
    pub named_classes: &'a [FrontendNamedClass],
}

/// A source class named by a class-valued annotation argument.
#[derive(Clone)]
pub struct FrontendNamedClass {
    pub classifier: TypeName,
    /// The class as a diagnostic names it without type arguments: `X<*, *>`.
    pub display_name: String,
    /// Primary-constructor value parameters in declaration order: source name and declared type.
    pub primary_constructor: Vec<(String, Ty)>,
    /// Each declared supertype with its type arguments as diagnostics render them, the class's
    /// own formals named by their owner (`T (of class X<T>)`).
    pub supertype_arguments: Vec<(TypeName, Vec<String>)>,
}

/// The constructor a plugin selected for a named class: the class, and the operand ordinal of the
/// generated caller passed to each primary-constructor parameter, in parameter order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendNamedClassConstruction {
    pub classifier: TypeName,
    pub operands: Box<[u32]>,
}

/// Applied annotations keyed by `ClassId`, plus target services required by native plugins.
/// Contexts are built exclusively from checked common IR: plugins never resolve source spelling.
pub struct PluginContext {
    pub class_annotations: HashMap<ClassId, Vec<TypeName>>,
    /// Annotation classifiers whose resolved declaration carries kotlinx.serialization's
    /// `@SerialInfo` meta-annotation.
    serial_info_annotations: crate::fx_hash::HashSet<TypeName>,
    target_type_descriptor: fn(Ty) -> Option<String>,
    /// The target names the getters a plugin calls by the property they are bound to, so no JVM
    /// descriptor is spelled for them.
    property_bound_getters: bool,
    /// Types this compilation does NOT declare, mapped to the serializer that already exists for
    /// them: the one a class names for itself with `@Serializable(with = …)`, or the one another
    /// file's or a dependency's compilation generated for its kind. A plugin can only DERIVE a
    /// serializer for what this file declares; for everything else only the declaration's facts
    /// say where the serializer is.
    external_serializers: crate::fx_hash::HashMap<TypeName, serialization::ExternalSerializer>,
    /// Serializer classes the ACTIVE runtime actually provides. A builtin mapping is only usable
    /// when the artifact on the classpath carries that class: `InstantSerializer` ships in newer
    /// kotlinx.serialization cores but not in supported older ones, and emitting a reference to a
    /// class that is not there fails at class-load rather than at compile time.
    runtime_serializers: crate::fx_hash::HashSet<TypeName>,
    /// Serializer classes this compilation does NOT declare that a property's `@Serializable(with =
    /// …)` names, on the property or inside its declared type (`List<@Serializable(with = S::class)
    /// T>`), mapped to whether the provider confirms an `object` (read through `INSTANCE`) rather
    /// than a class (constructed). Absent ⇒ the provider could not classify it.
    external_serializer_objects: crate::fx_hash::HashMap<TypeName, bool>,
    /// What each generated `$serializer` member inherits from the runtime declaration it overrides.
    generated_serializer_statuses: Option<crate::types::SerializationGeneratedMemberStatuses>,
    /// Serializable superclasses this compilation does NOT declare, with the element record their
    /// provider published (`None` when it could not describe them).
    external_serializable_parents: serialization::ExternalSerializableParents,
    /// The serial-info annotation classes this compilation does NOT declare, as their provider
    /// recorded them.
    external_annotation_shapes:
        crate::fx_hash::HashMap<TypeName, crate::types::AnnotationClassShape>,
}

impl Default for PluginContext {
    fn default() -> Self {
        Self {
            class_annotations: HashMap::default(),
            serial_info_annotations: crate::fx_hash::HashSet::default(),
            target_type_descriptor: no_target_type_descriptor,
            property_bound_getters: false,
            external_serializers: crate::fx_hash::HashMap::default(),
            runtime_serializers: crate::fx_hash::HashSet::default(),
            external_serializer_objects: crate::fx_hash::HashMap::default(),
            generated_serializer_statuses: None,
            external_serializable_parents: Default::default(),
            external_annotation_shapes: Default::default(),
        }
    }
}

impl Clone for PluginContext {
    fn clone(&self) -> Self {
        Self {
            class_annotations: self.class_annotations.clone(),
            serial_info_annotations: self.serial_info_annotations.clone(),
            target_type_descriptor: self.target_type_descriptor,
            property_bound_getters: self.property_bound_getters,
            external_serializers: self.external_serializers.clone(),
            runtime_serializers: self.runtime_serializers.clone(),
            external_serializer_objects: self.external_serializer_objects.clone(),
            generated_serializer_statuses: self.generated_serializer_statuses,
            external_serializable_parents: self.external_serializable_parents.clone(),
            external_annotation_shapes: self.external_annotation_shapes.clone(),
        }
    }
}

impl PluginContext {
    /// Add to each class of `ir` the annotations its own imply.
    fn with_implied_annotations(
        mut self,
        ir: &IrFile,
        implications: &[implied_annotations::AnnotationImplication],
        classifiers: &dyn crate::types::ClassifierFactSource,
    ) -> Self {
        if implications.is_empty() {
            return self;
        }
        let local_classes = ir
            .classes
            .iter()
            .map(|class| (class.fq_name_id(), class))
            .collect::<crate::fx_hash::HashMap<_, _>>();
        for annotations in self.class_annotations.values_mut() {
            implied_annotations::append_implied(implications, annotations, |applied, marker| {
                local_classes.get(&applied).map_or_else(
                    || {
                        classifiers
                            .classifier_annotations(applied)
                            .is_some_and(|meta| meta.iter().any(|meta| meta.annotation == marker))
                    },
                    |class| {
                        class
                            .applied_annotations
                            .applications()
                            .any(|meta| meta.internal == marker)
                    },
                )
            });
        }
        self
    }

    /// Add which of the file's applied annotations are serial-info ones, and the shapes of those
    /// declared elsewhere.
    fn with_serial_info(
        mut self,
        ir: &IrFile,
        classifiers: &dyn crate::types::ClassifierFactSource,
    ) -> Self {
        self.serial_info_annotations = serial_info_annotations(ir, classifiers);
        self.external_annotation_shapes = serialization::external_annotation_shapes(
            ir,
            self.serial_info_annotations.iter().copied(),
            classifiers,
        );
        self
    }

    pub(crate) fn external_annotation_shape(
        &self,
        annotation: TypeName,
    ) -> Option<&crate::types::AnnotationClassShape> {
        self.external_annotation_shapes.get(&annotation)
    }

    pub(crate) fn is_serial_info_annotation(&self, annotation: TypeName) -> bool {
        self.serial_info_annotations.contains(&annotation)
    }

    pub fn with_target_type_descriptor(mut self, f: fn(Ty) -> Option<String>) -> Self {
        self.target_type_descriptor = f;
        self
    }

    pub fn with_property_bound_getters(mut self) -> Self {
        self.property_bound_getters = true;
        self
    }

    pub fn property_bound_getters(&self) -> bool {
        self.property_bound_getters
    }

    pub fn target_type_descriptor(&self, ty: Ty) -> Option<String> {
        (self.target_type_descriptor)(ty)
    }

    /// Record the serializer that exists outside this compilation for each type that has one.
    pub fn with_external_serializers(
        mut self,
        serializers: crate::fx_hash::HashMap<TypeName, serialization::ExternalSerializer>,
    ) -> Self {
        self.external_serializers = serializers;
        self
    }

    /// Record which serializer classes the active runtime provides.
    pub(crate) fn with_runtime_serializers(
        mut self,
        serializers: crate::fx_hash::HashSet<TypeName>,
    ) -> Self {
        self.runtime_serializers = serializers;
        self
    }

    /// Record the provider-confirmed kind of each external serializer class a property names.
    pub(crate) fn with_external_serializer_objects(
        mut self,
        objects: crate::fx_hash::HashMap<TypeName, bool>,
    ) -> Self {
        self.external_serializer_objects = objects;
        self
    }

    /// Record what each generated `$serializer` member inherits from the runtime.
    pub(crate) fn with_generated_serializer_statuses(
        mut self,
        statuses: crate::types::SerializationGeneratedMemberStatuses,
    ) -> Self {
        self.generated_serializer_statuses = Some(statuses);
        self
    }

    pub(crate) fn generated_serializer_statuses(
        &self,
    ) -> Option<crate::types::SerializationGeneratedMemberStatuses> {
        self.generated_serializer_statuses
    }

    /// Record the serializable superclasses this compilation extends without declaring them.
    pub(crate) fn with_external_serializable_parents(
        mut self,
        parents: serialization::ExternalSerializableParents,
    ) -> Self {
        self.external_serializable_parents = parents;
        self
    }

    /// The element record of `classifier`, a serializable superclass this compilation does not
    /// declare: `None` when it is not one, `Some(None)` when its provider could not describe it.
    pub(crate) fn external_serializable_parent(
        &self,
        classifier: TypeName,
    ) -> Option<Option<&crate::types::SerializableClassElements>> {
        self.external_serializable_parents
            .get(&classifier)
            .map(Option::as_ref)
    }

    /// Whether external serializer class `serializer` is an `object`; `None` when the provider did
    /// not classify it.
    pub(crate) fn external_serializer_is_object(&self, serializer: TypeName) -> Option<bool> {
        self.external_serializer_objects.get(&serializer).copied()
    }

    /// Whether the active runtime provides `serializer`. A builtin mapping must consult this before
    /// emitting a reference: a class absent from the artifact on the classpath would only fail when
    /// the JVM tried to load it.
    pub(crate) fn runtime_provides(&self, serializer: TypeName) -> bool {
        self.runtime_serializers.contains(&serializer)
    }

    /// The serializer that exists outside this file for `classifier`, when there is one.
    pub fn external_serializer(
        &self,
        classifier: TypeName,
    ) -> Option<&serialization::ExternalSerializer> {
        self.external_serializers.get(&classifier)
    }

    /// `ClassId`s carrying the exact resolved annotation identity.
    pub fn classes_with(&self, annotation: TypeName) -> Vec<ClassId> {
        let mut ids: Vec<ClassId> = self
            .class_annotations
            .iter()
            .filter(|(_, annotations)| annotations.contains(&annotation))
            .map(|(&id, _)| id)
            .collect();
        ids.sort_unstable(); // deterministic order (HashMap iteration is not)
        ids
    }

    pub fn has_annotation(&self, class: ClassId, annotation: TypeName) -> bool {
        self.class_annotations
            .get(&class)
            .is_some_and(|annotations| annotations.contains(&annotation))
    }

    fn ir_property_annotations<'ir>(
        &self,
        ir: &'ir IrFile,
        class: ClassId,
        property: &str,
    ) -> Option<&'ir crate::ir::DeclarationAnnotations> {
        let class = ir.classes.get(class as usize)?;
        let source_order = class
            .properties
            .iter()
            .find(|candidate| candidate.name == property)?
            .source_order;
        class
            .property_annotations
            .iter()
            .find(|annotations| annotations.source_order == source_order)
            .map(|annotations| &annotations.annotations)
    }

    fn annotation_named(
        annotations: &crate::ir::DeclarationAnnotations,
        annotation: TypeName,
    ) -> Option<&crate::ir::AppliedAnnotation> {
        annotations
            .applications()
            .find(|application| application.internal == annotation)
    }

    pub fn class_annotation_class_literal(
        &self,
        ir: &IrFile,
        class: ClassId,
        annotation: TypeName,
    ) -> Option<TypeName> {
        let value = ir
            .classes
            .get(class as usize)
            .and_then(|class| Self::annotation_named(&class.applied_annotations, annotation))
            .and_then(|annotation| annotation.values.first())
            .map(|(_, value)| value)?;
        match value {
            crate::ir::AnnoValue::Class(ty) => ty.kotlin_class_internal(),
            _ => None,
        }
    }

    pub fn property_annotation_class_literal(
        &self,
        ir: &IrFile,
        class: ClassId,
        property: &str,
        annotation: TypeName,
    ) -> Option<TypeName> {
        let value = self
            .ir_property_annotations(ir, class, property)
            .and_then(|annotations| Self::annotation_named(annotations, annotation))
            .and_then(|annotation| annotation.values.first())
            .map(|(_, value)| value)?;
        match value {
            crate::ir::AnnoValue::Class(ty) => ty.kotlin_class_internal(),
            _ => None,
        }
    }

    pub fn property_annotation_const_string(
        &self,
        ir: &IrFile,
        class: ClassId,
        property: &str,
        annotation: TypeName,
    ) -> Option<crate::kt_string::KtString> {
        let value = self
            .ir_property_annotations(ir, class, property)
            .and_then(|annotations| Self::annotation_named(annotations, annotation))
            .and_then(|annotation| annotation.values.first())
            .map(|(_, value)| value)?;
        match value {
            crate::ir::AnnoValue::Const(crate::ir::IrConst::String(value)) => Some(value.clone()),
            _ => None,
        }
    }

    /// The annotation applications on `class`'s property `property`, in source order.
    pub(crate) fn property_applications<'ir>(
        &self,
        ir: &'ir IrFile,
        class: ClassId,
        property: &str,
    ) -> impl Iterator<Item = &'ir crate::ir::AppliedAnnotation> {
        self.ir_property_annotations(ir, class, property)
            .into_iter()
            .flat_map(|annotations| annotations.applications_of_every_retention())
    }

    pub fn property_has_annotation(
        &self,
        ir: &IrFile,
        class: ClassId,
        property: &str,
        annotation: TypeName,
    ) -> bool {
        self.ir_property_annotations(ir, class, property)
            .is_some_and(|annotations| Self::annotation_named(annotations, annotation).is_some())
    }

    /// The checked declared spelling of `class`'s ordinary property `property`: the same tree, with
    /// the same checked type-use annotation applications, that the property's `@Metadata` records.
    /// The source name locates the already selected serializable field inside this class; its stable
    /// declaration order selects the spelling, so a same-named member extension cannot replace it.
    /// The empty spelling when the declared type spelled no alias and carried no recorded
    /// type-use annotation.
    pub fn property_declared_type<'ir>(
        &self,
        ir: &'ir IrFile,
        class: ClassId,
        property: &str,
    ) -> &'ir crate::ir::Spelled {
        ir.classes
            .get(class as usize)
            .and_then(|class| {
                let property = class
                    .properties
                    .iter()
                    .find(|candidate| candidate.name == property)?;
                ir.prop_declared_spellings
                    .get(&(class.fq_name_id(), property.source_order))
            })
            .map_or(crate::ir::Spelled::NONE, |spellings| &spellings.ret)
    }

    /// The declared type of `class`'s ordinary property `property`.
    pub fn property_type(&self, ir: &IrFile, class: ClassId, property: &str) -> Option<Ty> {
        ir.classes
            .get(class as usize)?
            .properties
            .iter()
            .find(|candidate| candidate.name == property)
            .map(|property| property.ty)
    }

    pub fn property_canonical_type(
        &self,
        ir: &IrFile,
        class: ClassId,
        property: &str,
    ) -> Option<TypeName> {
        ir.classes
            .get(class as usize)
            .and_then(|class| {
                class
                    .properties
                    .iter()
                    .find(|candidate| candidate.name == property)
            })
            .map(|property| property.ty)
            .and_then(|ty| ty.non_null().kotlin_class_internal())
    }

    pub fn file_annotation_mentions_canonical_type(
        &self,
        ir: &IrFile,
        annotation: TypeName,
        canonical_type: TypeName,
    ) -> bool {
        Self::annotation_named(&ir.file_annotations, annotation).is_some_and(|annotation| {
            annotation
                .values
                .iter()
                .any(|(_, value)| annotation_value_mentions_class(value, canonical_type))
        })
    }

    /// Build a plugin context exclusively from checked common IR. All annotation arguments have
    /// already been resolved and folded by the frontend; no parser declaration or source spelling
    /// is available to plugin realization.
    pub fn from_ir(ir: &IrFile) -> PluginContext {
        let mut context = PluginContext::default();
        for (class, declaration) in ir.classes.iter().enumerate() {
            let annotations = declaration
                .applied_annotations
                .applications()
                .map(|annotation| annotation.internal)
                // A plugin reads SOURCE applications too, as kotlinc's IR keeps them. They
                // follow the retained ones, which keeps those ordinals.
                .chain(
                    declaration
                        .applied_annotations
                        .source_applications()
                        .iter()
                        .copied(),
                )
                .collect::<Vec<_>>();
            if !annotations.is_empty() {
                context.class_annotations.insert(class as u32, annotations);
            }
        }
        context
    }
}

fn annotation_value_mentions_class(value: &crate::ir::AnnoValue, canonical_type: TypeName) -> bool {
    match value {
        crate::ir::AnnoValue::Class(ty) => ty.kotlin_class_internal() == Some(canonical_type),
        crate::ir::AnnoValue::Annotation(annotation) => annotation
            .values
            .iter()
            .any(|(_, value)| annotation_value_mentions_class(value, canonical_type)),
        crate::ir::AnnoValue::Array(values) => values
            .iter()
            .any(|value| annotation_value_mentions_class(value, canonical_type)),
        crate::ir::AnnoValue::Const(_) | crate::ir::AnnoValue::Enum { .. } => false,
    }
}

fn no_target_type_descriptor(_ty: Ty) -> Option<String> {
    None
}

/// A native IR plugin with explicit hooks for supertype generation, declaration generation, and IR
/// body transformation.
pub trait IrPlugin: Send + Sync {
    fn name(&self) -> &str;

    /// Contribute declarations that source code may reference. These declarations are published
    /// before checking; their bodies and target-specific realization remain later plugin phases.
    fn generate_frontend_declarations(
        &self,
        _ctx: &FrontendClassContext<'_>,
        _members: &mut Vec<FrontendCallable>,
    ) {
    }

    /// Publish exact generated nested-class identities alongside the source classifier header.
    /// Consumers must not reconstruct these declarations from annotation or JVM-name spellings.
    fn publish_frontend_generated_classifiers(
        &self,
        _header: &FrontendClassifierHeader<'_>,
        _classifiers: &mut Vec<crate::types::GeneratedClassifierFact>,
    ) {
    }

    /// Attach plugin-owned expression plans after core has selected declarations and overloads.
    /// Implementations must identify an exact selected declaration; this hook is not a fallback name
    /// resolver and must never change the type checker's result.
    fn plan_frontend_expressions(
        &self,
        _ctx: &FrontendExpressionContext<'_>,
        _plans: &mut Vec<(crate::ast::ExprId, PluginExpressionPlan)>,
    ) {
    }

    /// Report a source class the plugin rejects, as kotlinc's plugin checkers do. This runs in the
    /// frontend, so a rejected class never reaches backend generation.
    fn check_frontend_class(
        &self,
        _ctx: &FrontendClassCheckContext<'_>,
        _diagnostics: &mut Vec<FrontendPluginDiagnostic>,
    ) {
    }

    /// The serial elements of a source class whose `write$Self` and deserialization constructor
    /// the plugin commits to generating, published before any file is lowered so that a subclass
    /// in another file of the module inherits them as one in a dependency would. `None` for a
    /// class the plugin generates no such members for, or whose elements it cannot describe
    /// exactly.
    fn declared_serializable_elements(
        &self,
        _class: &FrontendDeclaredClass<'_>,
    ) -> Option<crate::types::SerializableClassElements> {
        None
    }

    /// Select the primary constructor through which the plugin's generated code constructs a class
    /// one of the classifier's annotations names, reporting a constructor that breaks the plugin's
    /// contract instead. Runs once per source classifier, while its declarations are live.
    fn select_named_class_constructor(
        &self,
        _ctx: &FrontendNamedClassContext<'_>,
        _diagnostics: &mut Vec<FrontendPluginDiagnostic>,
    ) -> Option<FrontendNamedClassConstruction> {
        None
    }

    /// Annotations this plugin reads through a meta-annotation, as a `@MetaSerializable`
    /// annotation class stands for `@Serializable`. Every view a plugin gets of a class's
    /// annotations includes what they imply.
    fn annotation_implications(&self) -> Vec<implied_annotations::AnnotationImplication> {
        Vec::new()
    }

    /// Annotations that make `open` the default modality of the classes they match and of the
    /// members those classes declare, as kotlinc's FIR status transformer for all-open does. A class
    /// matches when it, a meta-annotation of one of its annotations at any depth, or one of its
    /// supertypes carries one of them. The frontend applies the status before any declaration's
    /// modality is published, so every later phase sees the transformed declaration.
    fn open_by_default_annotations(&self) -> &[TypeName] {
        &[]
    }

    /// Annotations that give the classes they match a generated zero-argument constructor, as
    /// kotlinc's no-arg plugin does. Classes match as for [`Self::open_by_default_annotations`].
    /// The frontend decides which classes get one and reports the plugin's errors; lowering builds
    /// the constructor from that decision.
    fn no_arg_constructor_annotations(&self) -> &[TypeName] {
        &[]
    }

    /// Annotations whose interfaces take a SAM conversion's first parameter as the converted
    /// function's receiver, as kotlinc's sam-with-receiver plugin does. Only an annotation applied
    /// directly to the interface that declares the abstract method counts.
    fn sam_with_receiver_annotations(&self) -> &[TypeName] {
        &[]
    }

    /// Annotations whose classes an assignment to a `val` property calls `assign` on, as kotlinc's
    /// assignment plugin does: `target.p = v` becomes `target.p.assign(v)` when the class of `p`'s
    /// type, or one of its supertypes, carries one.
    fn assignment_annotations(&self) -> &[TypeName] {
        &[]
    }

    /// Whether this plugin's transformation owns `entry`, so its calls pass the mask of omitted
    /// default arguments the entry ends with (Compose's `@Composable` declarations, whose entry
    /// takes the composer, `$changed` and `$default`). A declaration of another role or shape has
    /// nothing to realize an omitted default, whatever plugins are enabled.
    fn passes_transformed_entry_defaults(&self, _entry: &TransformedEntry<'_>) -> bool {
        false
    }

    /// Whether this plugin replaces the calls of the dependency declarations `owner` declares.
    /// kotlinc runs such a plugin before its inliner, so common lowering keeps these calls for the
    /// plugin instead of expanding an inline declaration from its serialized body.
    fn replaces_dependency_calls_of(&self, _owner: crate::types::SemanticCallableOwner) -> bool {
        false
    }

    /// As [`Self::replaces_dependency_calls_of`], for a plugin that replaces the calls of single
    /// functions of `owner` and leaves the rest to be inlined.
    fn replaces_dependency_function(
        &self,
        _owner: crate::types::SemanticCallableOwner,
        _name: &str,
    ) -> bool {
        false
    }

    /// Whether this plugin lowers the calls of the inline dependency functions `owner` declares
    /// before they are serialized. A compilation that writes a library keeps other inline calls
    /// for the program that links it, but these it expands from their serialized bodies, so the
    /// plugin lowers what they do with its declarations, as kotlinc's plugin lowers them before
    /// serialization.
    fn expands_dependency_inline_calls_of(
        &self,
        _owner: crate::types::SemanticCallableOwner,
    ) -> bool {
        false
    }

    /// Add interfaces or superclasses to existing classes.
    fn generate_supertypes(&self, _ir: &mut IrFile, _ctx: &PluginContext) {}

    /// The runtime functions the plugin's generated code may call, by declaration and name. It
    /// lists every one it can request in [`Self::record_source_facts`]: resolution reads their
    /// declarations once, and a request for any other function is an error.
    fn runtime_requirements(&self) -> Vec<runtime_declarations::RuntimeRequirement> {
        Vec::new()
    }

    /// The functions whose every overload the plugin may choose among when it rewrites a call.
    fn runtime_overload_requirements(&self) -> Vec<runtime_declarations::RuntimeOverloads> {
        Vec::new()
    }

    /// Declare the Kotlin-visible classes and members the plugin generates. This runs at the
    /// frontend/backend handoff, before any target sees the file, so every target's declaration
    /// record includes them. A generated function's body is a placeholder until
    /// [`Self::complete_declarations`]; nothing here may name a target representation.
    fn generate_declarations(&self, _ir: &mut IrFile, _ctx: &PluginContext) {}

    /// Record what the plugin's later phases need from the file's source text, which no target
    /// phase can read, select the runtime declarations its generated code calls, and reject every
    /// construct the plugin does not implement. This runs at the frontend/backend handoff, once the
    /// dependency declarations the file selected are frozen.
    fn record_source_facts(
        &self,
        _ir: &mut IrFile,
        _source: &PluginSourceView<'_>,
        _runtime: &mut dyn runtime_declarations::PluginRuntime,
        _rejections: &mut Vec<PluginRejection>,
    ) {
    }

    /// Realize the declared members for the target: their bodies, and the storage and helpers
    /// that have no Kotlin declaration of their own.
    fn complete_declarations(&self, _ir: &mut IrFile, _ctx: &PluginContext) {}

    /// Fill in or rewrite method bodies after IR lowering.
    fn transform_bodies(&self, _ir: &mut IrFile, _ctx: &PluginContext) {}

    /// The class metadata extension fields this plugin owns; no two registered plugins share one.
    fn class_metadata_fields(&self) -> &'static [u32] {
        &[]
    }

    /// Write this plugin's extension fields of `class`'s metadata. A target calls it while it
    /// serializes that record, after every core field; see [`class_metadata`].
    fn write_class_metadata(
        &self,
        _ir: &IrFile,
        _class: &crate::ir::IrClass,
        _out: &mut class_metadata::ClassMetadataExtensions<'_>,
    ) {
    }
}

/// The source a file's common IR was lowered from, as the frontend/backend handoff still holds it.
pub struct PluginSourceView<'a> {
    /// The file's text as written; spans are UTF-8 byte offsets into it.
    pub text: &'a str,
    /// The file's simple name (`Main.kt`).
    pub file_name: &'a str,
    pub source: crate::ir::SourceFileId,
    /// What the handoff answers about the file's checked nodes and selected declarations.
    pub checked: &'a dyn CheckedSourceFacts,
}

impl PluginSourceView<'_> {
    /// The span of the call `expression`'s own syntax, which kotlinc's call offsets begin at.
    pub fn call_span(
        &self,
        ir: &IrFile,
        expression: crate::ir::ExprId,
    ) -> Option<crate::diag::Span> {
        self.checked.call_span(ir, expression)
    }

    /// The span in this file that `expression` was lowered from, when it has one.
    pub fn expression_span(
        &self,
        ir: &IrFile,
        expression: crate::ir::ExprId,
    ) -> Option<crate::diag::Span> {
        self.checked.expression_span(ir, expression)
    }
}

/// The checked facts behind a file's common IR that only the frontend/backend handoff holds.
pub trait CheckedSourceFacts {
    /// Each named source value or context parameter, with its checked declaration type.
    fn value_parameters(&self) -> &[(crate::diag::Span, Ty)];

    /// The span in this file that `expression` was lowered from, when it has one.
    fn expression_span(
        &self,
        ir: &IrFile,
        expression: crate::ir::ExprId,
    ) -> Option<crate::diag::Span>;
    /// The span of the call `expression`'s own syntax: the whole expression, or for a qualified
    /// call (`lib.f(x)`) its selector (`f(x)`), where kotlinc's call offsets begin.
    fn call_span(&self, ir: &IrFile, expression: crate::ir::ExprId) -> Option<crate::diag::Span> {
        let span = self.expression_span(ir, expression)?;
        Some(match ir.selector_offset(expression) {
            Some(offset) => crate::diag::Span::new(offset, span.hi),
            None => span,
        })
    }
    /// The checked annotations of the dependency function a call selected by `callable`.
    fn dependency_annotations(&self, callable: crate::ir::ExternalCallableId) -> &[TypeName];
    /// The declaring owner and Kotlin name of the dependency function a call selected by
    /// `callable`, as its provider normalized them.
    fn dependency_callable(
        &self,
        callable: crate::ir::ExternalCallableId,
    ) -> Option<DependencyDeclaration<'_>>;
    /// The declaring owner and Kotlin name of the dependency property a read or write selected by
    /// `property`.
    fn dependency_property(
        &self,
        property: crate::ir::ExternalPropertyId,
    ) -> Option<DependencyDeclaration<'_>>;
    /// The getter a dependency property read calls, as the call of it the backend makes: the
    /// declaration whose annotations say what role the read has, and the callee that names it with
    /// the checked receiver slot and substitutions. `None` when `operation` is no such read.
    fn dependency_property_getter(
        &self,
        operation: &crate::ir::IrCheckedOperation,
    ) -> Option<DependencyGetter>;
    /// The module function the call at `expression` selected, when it selected one.
    fn module_callee(
        &self,
        ir: &IrFile,
        expression: crate::ir::ExprId,
    ) -> Option<module_functions::ModuleCallee<'_>>;
    /// The declaration shape of the dependency function a call selected by `callable`.
    fn dependency_shape(
        &self,
        callable: crate::ir::ExternalCallableId,
    ) -> Option<DependencyCallableShape>;
}

/// The getter a dependency property read calls.
pub struct DependencyGetter {
    /// The getter's declaration.
    pub getter: crate::ir::ExternalCallableId,
    /// The callee that calls it, or why the read is no ordinary call of it.
    pub callee: Result<crate::ir::Callee, &'static str>,
    /// The receiver the read evaluates, which the call takes in the slot the callee names.
    pub receiver: Option<crate::ir::ExprId>,
}

/// A dependency declaration a checked call or property access selected: the package or classifier
/// that declares it and its Kotlin name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DependencyDeclaration<'a> {
    pub owner: TypeName,
    pub name: &'a str,
}

/// A selected library declaration whose compiled entry ends with the mask of omitted default
/// arguments after parameters a compiler plugin's transformation appended.
pub struct TransformedEntry<'a> {
    /// The annotations the declaration carries, which say what role it has.
    pub annotations: &'a [TypeName],
    /// The parameters its compiled entry takes after its source parameters.
    pub synthetic: &'a [Ty],
    /// How many source parameters the declaration has, which the appended words follow.
    pub parameters: usize,
}

/// What a plugin reads of a dependency function's declaration besides its parameter types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyCallableShape {
    /// An `inline` function, whose body a call splices.
    pub inline: bool,
    /// An extension function, whose receiver is its first source parameter.
    pub extension: bool,
    /// A function with context parameters, which take values ahead of its source parameters.
    pub context_parameters: bool,
    /// A source parameter declares a default value.
    pub defaults: bool,
    /// Per value parameter, whether it declares a default value. An inline function's body
    /// stores that default into the parameter, so a lambda passed for it is not spliced.
    pub default_parameters: crate::libraries::ParamFlags,
    /// The parameters the declaration's compiled entry takes after its source parameters, which
    /// a plugin's transformation appended (Compose's composer, `$changed` and `$default`). Empty
    /// when it takes none, or when its entry does not begin with the source parameters.
    pub synthetic_parameters: Box<[Ty]>,
    /// Per logical parameter, whether its declared type is a `@Composable` function type.
    pub composable_parameters: crate::libraries::ParamFlags,
    /// The applier scheme the compiled declaration records, when it records one.
    pub target_scheme: Option<Box<str>>,
    /// Per value parameter, context parameters included and the extension receiver excluded, the
    /// `noinline`/`crossinline` modifier the declaration wrote. An inline function's call splices
    /// the lambda of a parameter that is not `noinline`.
    pub inline_modifiers: Box<[crate::types::InlineParameterModifier]>,
    /// The declared types of the source parameters, before the call's substitution: contexts,
    /// extension receiver, then values. `None` when the provider published none.
    pub declared_parameters: Option<Box<[Ty]>>,
}

/// A construct a native plugin does not implement, reported as an error at `span`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRejection {
    pub span: crate::diag::Span,
    pub message: String,
    /// The plugin does not implement the construct yet, so kotlinc compiles source it rejects. False
    /// when the source is invalid under the plugin's own rules, which kotlinc's plugin reports too.
    pub refusal: bool,
}

/// Run each native plugin's [`IrPlugin::record_source_facts`] over a file at the handoff.
pub fn record_enabled_source_facts(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    source: &PluginSourceView<'_>,
    runtime: &mut dyn runtime_declarations::PluginRuntime,
) -> Vec<PluginRejection> {
    let mut rejections = Vec::new();
    if plugins.is_empty() {
        return rejections;
    }
    plugins
        .host(module_name)
        .record_source_facts(ir, source, runtime, &mut rejections);
    rejections
}

/// Declare what this compilation's native plugins generate, at the frontend/backend handoff.
/// Annotation names and values have already been resolved and folded, so neither reparsed source
/// nor spelling participates. `plugins` is the same selection the frontend ran; with none selected
/// this is a no-op.
pub fn declare_enabled(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    generated_serializer_statuses: Option<crate::types::SerializationGeneratedMemberStatuses>,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    let implications = plugins.host(module_name).annotation_implications();
    let mut ctx =
        PluginContext::from_ir(ir).with_implied_annotations(ir, &implications, classifiers);
    if !triggered(ir, plugins, &ctx) {
        return;
    }
    if let Some(statuses) = generated_serializer_statuses {
        ctx = ctx.with_generated_serializer_statuses(statuses);
    }
    // A class's generated members are declared over every element it inherits, those of a
    // superclass compiled apart from this file included.
    let parents = serialization::external_serializable_parents(ir, &ctx, classifiers);
    let ctx = ctx
        .with_external_serializable_parents(parents)
        .with_serial_info(ir, classifiers);
    plugins.host(module_name).declare(ir, &ctx);
}

/// Realize what [`declare_enabled`] declared for a target backend, and rewrite the plugins'
/// expressions in source bodies.
pub fn complete_enabled(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    target_type_descriptor: fn(Ty) -> Option<String>,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    let ctx = PluginContext::from_ir(ir).with_target_type_descriptor(target_type_descriptor);
    complete_in(ir, plugins, module_name, ctx, classifiers);
}

/// [`complete_enabled`] for a KLIB target, which spells no JVM descriptor: a getter a plugin calls
/// is named by the property it is bound to.
pub fn complete_enabled_for_klib(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    let ctx = PluginContext::from_ir(ir).with_property_bound_getters();
    complete_in(ir, plugins, module_name, ctx, classifiers);
}

fn complete_in(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    ctx: PluginContext,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    generate_in(ir, plugins, module_name, ctx, classifiers);
    // The plugins have now added every consumer they synthesize, so the capture storage their
    // files still leave unread can go. A plugin-less file retired it at the handoff.
    if !plugins.is_empty() {
        let captures = std::mem::take(&mut ir.deferred_capture_storage);
        ir.retire_unread_capture_storage(&captures);
    }
}

fn generate_in(
    ir: &mut IrFile,
    plugins: &registry::NativePlugins,
    module_name: &str,
    ctx: PluginContext,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    let implications = plugins.host(module_name).annotation_implications();
    let ctx = ctx.with_implied_annotations(ir, &implications, classifiers);
    if !triggered(ir, plugins, &ctx) {
        return;
    }
    record_external_value_classes(ir, classifiers);
    let parents = serialization::external_serializable_parents(ir, &ctx, classifiers);
    let external = external_serializers(
        ir,
        classifiers,
        serialization::inherited_element_types(ir, &parents),
    );
    let ctx = ctx
        .with_serial_info(ir, classifiers)
        .with_external_serializers(external)
        .with_runtime_serializers(runtime_serializers(classifiers))
        .with_external_serializer_objects(declared_serializer_objects(ir, classifiers, &parents))
        .with_external_serializable_parents(parents);
    plugins.host(module_name).complete(ir, &ctx);
}

/// Whether a selected plugin has anything to do in `ir`: a planned plugin expression or a class
/// carrying its trigger annotation.
fn triggered(ir: &IrFile, plugins: &registry::NativePlugins, ctx: &PluginContext) -> bool {
    if plugins.is_empty() {
        return false;
    }
    let uses_serialization = ir.exprs.iter().any(|expression| {
        matches!(
            expression,
            crate::ir::IrExpr::PluginPlaceholder {
                plugin: "serialization",
                ..
            }
        )
    });
    uses_serialization
        || ir.compose.is_some()
        || ir.plugin_facts.contains::<atomicfu::AtomicfuFileFacts>()
        || ir.parcelize.is_some()
        || !ctx
            .classes_with(crate::types::type_name(serialization::SERIALIZABLE_FQ))
            .is_empty()
        || serialization::serial_info_markers()
            .into_iter()
            .any(|marker| !ctx.classes_with(marker).is_empty())
}

/// The provider-confirmed kind of every serializer class a property's `@Serializable(with = …)`
/// names, on the property itself or on its declared type and type arguments, that this compilation
/// does not declare (a declared one is classified from its own IR class). An element a serializable
/// superclass compiled apart from this file publishes names its serializer the same way.
fn declared_serializer_objects(
    ir: &IrFile,
    classifiers: &dyn crate::types::ClassifierFactSource,
    parents: &serialization::ExternalSerializableParents,
) -> crate::fx_hash::HashMap<TypeName, bool> {
    let serializable = crate::types::type_name(serialization::SERIALIZABLE_FQ);
    let declared = ir
        .classes
        .iter()
        .map(|class| class.fq_name_id())
        .collect::<crate::fx_hash::HashSet<_>>();
    let property_annotations = ir
        .classes
        .iter()
        .flat_map(|class| &class.property_annotations)
        .flat_map(|property| property.annotations.applications())
        .filter(|annotation| annotation.internal == serializable)
        .flat_map(|annotation| &annotation.values)
        .filter_map(|(_, value)| match value {
            crate::ir::AnnoValue::Class(serializer) => serializer.kotlin_class_internal(),
            _ => None,
        });
    let mut type_annotations = Vec::new();
    for spelling in ir.prop_declared_spellings.values() {
        serialization::named_serializers(&spelling.ret, &mut type_annotations);
    }
    let mut inherited = Vec::new();
    for element in parents
        .values()
        .flatten()
        .flat_map(|record| &*record.elements)
    {
        inherited.extend(element.serializer);
        serialization::named_serializers(&element.type_spelling, &mut inherited);
    }
    property_annotations
        .chain(type_annotations)
        .chain(inherited)
        .filter(|serializer| !declared.contains(serializer))
        .filter_map(|serializer| Some((serializer, classifiers.classifier_is_object(serializer)?)))
        .collect()
}

fn serial_info_annotations(
    ir: &IrFile,
    classifiers: &dyn crate::types::ClassifierFactSource,
) -> crate::fx_hash::HashSet<TypeName> {
    let local_classes = ir
        .classes
        .iter()
        .map(|class| (class.fq_name_id(), class))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    ir.classes
        .iter()
        .flat_map(|class| {
            class
                .property_annotations
                .iter()
                .flat_map(|property| property.annotations.applications_of_every_retention())
                .chain(class.applied_annotations.applications_of_every_retention())
                // An enum entry has no property: its annotations are its static field's.
                .chain(
                    class
                        .field_annotations
                        .iter()
                        .flat_map(|field| field.annotations.applications_of_every_retention()),
                )
        })
        .map(|application| application.internal)
        .collect::<crate::fx_hash::HashSet<_>>()
        .into_iter()
        .filter(|&annotation| {
            local_classes.get(&annotation).is_some_and(|class| {
                class
                    .applied_annotations
                    .applications()
                    .any(|meta| serialization::is_serial_info_marker(meta.internal))
            }) || classifiers
                .classifier_annotations(annotation)
                .is_some_and(|annotations| {
                    annotations
                        .iter()
                        .any(|meta| serialization::is_serial_info_marker(meta.annotation))
                })
        })
        .collect()
}

/// Publish the value classes this file's fields refer to without declaring into common IR's one
/// value-class fact table. Follow underlying types transitively so a field of `Outer`, whose sole
/// property is sibling-file `Inner`, never depends on an unrelated direct mention of `Inner`.
fn record_external_value_classes(
    ir: &mut IrFile,
    classifiers: &dyn crate::types::ClassifierFactSource,
) {
    fn collect(ty: Ty, out: &mut Vec<TypeName>) {
        match ty.kind() {
            TyKind::Obj(name, arguments) => {
                out.push(name);
                for argument in arguments {
                    collect(*argument, out);
                }
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => collect(inner, out),
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner) => collect(inner, out),
            TyKind::Fun(signature) => {
                signature
                    .params
                    .iter()
                    .copied()
                    .for_each(|parameter| collect(parameter, out));
                collect(signature.ret, out);
            }
            TyKind::TyParam(_, bound) => collect(bound, out),
            _ => {}
        }
    }
    let declared = ir
        .classes
        .iter()
        .map(|class| {
            (
                class.fq_name,
                if class.is_value {
                    class.fields.first().map(|field| field.ty)
                } else {
                    None
                },
            )
        })
        .collect::<crate::fx_hash::HashMap<_, _>>();
    let mut referenced = Vec::new();
    for class in &ir.classes {
        for field in &class.fields {
            collect(field.ty, &mut referenced);
        }
    }
    let mut visited = crate::fx_hash::HashSet::default();
    let mut resolved = Vec::new();
    while let Some(name) = referenced.pop() {
        if !visited.insert(name) {
            continue;
        }
        if let Some(underlying) = declared.get(&name) {
            if let Some(underlying) = underlying {
                collect(*underlying, &mut referenced);
            }
            continue;
        }
        let Some(underlying) = classifiers.classifier_value_underlying(name) else {
            continue;
        };
        collect(underlying, &mut referenced);
        resolved.push((
            name,
            underlying,
            classifiers.classifier_value_declaration(name),
        ));
    }
    for (name, underlying, declaration) in resolved {
        ir.insert_external_value_class_name(name, underlying);
        if let Some(declaration) = declaration {
            ir.insert_external_value_class_declaration(name, declaration);
        }
    }
}

/// Field classifiers this file does not declare, normalized through the single checked provider.
/// Which of the runtime-dependent builtin serializers the ACTIVE artifact carries. Only classes that
/// are not present in every supported kotlinx.serialization version need listing: the long-standing
/// primitives are always there, so probing them would cost lookups for no decision.
fn runtime_serializers(
    classifiers: &dyn crate::types::ClassifierFactSource,
) -> crate::fx_hash::HashSet<TypeName> {
    serialization::element_serializer::runtime_dependent_serializers()
        .filter(|&serializer| classifiers.classifier_annotations(serializer).is_some())
        .collect()
}

/// The serializer of every classifier this file's generated serializers name without declaring
/// it: its fields' types, and `inherited` — the elements its classes inherit from superclasses
/// compiled apart from it.
fn external_serializers(
    ir: &IrFile,
    classifiers: &dyn crate::types::ClassifierFactSource,
    inherited: Vec<Ty>,
) -> crate::fx_hash::HashMap<TypeName, serialization::ExternalSerializer> {
    let serializable = crate::types::type_name(serialization::SERIALIZABLE_FQ);
    // Whether an application among `annotations` is a `@SerialInfo` annotation, or one whose
    // meta-annotations the facts cannot state, which then cannot be shown not to be one.
    let carries_serial_info = |annotations: &[crate::types::ResolvedAnnotation]| {
        annotations.iter().any(|application| {
            classifiers
                .classifier_annotations(application.annotation)
                .is_none_or(|meta| {
                    meta.iter().any(|annotation| {
                        serialization::is_serial_info_marker(annotation.annotation)
                    })
                })
        })
    };
    external_classifier_candidates_with(ir, inherited)
        .filter_map(|classifier| {
            let annotations = serialization::classifier_annotations(classifiers, classifier)?;
            let application = annotations
                .iter()
                .find(|annotation| annotation.annotation == serializable);
            // Annotation values cross this boundary only as checked, named semantic facts. An
            // unnamed positional value is retained source reconstruction, not a stable contract.
            let custom = application.and_then(|annotation| {
                annotation
                    .arguments
                    .iter()
                    .filter(|(name, _)| name == "with")
                    .find_map(|(_, value)| match value {
                        crate::types::AnnotationValue::Class(serializer) => {
                            serializer.kotlin_class_internal()
                        }
                        _ => None,
                    })
            });
            let mut serializer = match (custom, application) {
                (Some(custom), _) if classifiers.classifier_is_object(custom) == Some(true) => {
                    serialization::ExternalSerializer::Singleton(custom)
                }
                // A serializer CLASS is reached through the classifier's generated companion
                // `serializer(…)`, which constructs it; the accessor check below confirms the
                // provider published that exact accessor.
                (Some(custom), _) if classifiers.classifier_is_object(custom) == Some(false) => {
                    let mut declaration = classifiers.classifier_declaration(classifier)?;
                    if declaration.companion.is_none() {
                        declaration.companion = classifiers.serialization_companion(classifier);
                    }
                    serialization::custom_class_serializer(&declaration)?
                }
                (Some(_), _) => return None,
                // What the declaration's compilation generated depends on its kind; a classifier
                // whose facts cannot name it has no entry, and an element of it is underivable.
                (None, Some(_)) => {
                    let mut declaration = classifiers.classifier_declaration(classifier)?;
                    if declaration.companion.is_none() {
                        declaration.companion = classifiers.serialization_companion(classifier);
                    }
                    match serialization::generated_external_serializer(
                        classifier,
                        &declaration,
                        &annotations,
                    ) {
                        Some(serializer) => serializer,
                        None if declaration.kind
                            == crate::types::ClassifierDeclarationKind::Class
                            && !declaration.is_abstract
                            && declaration.own_type_parameter_count == 0 =>
                        {
                            let generated =
                                classifiers.generated_serializer_singleton(classifier)?;
                            serialization::ExternalSerializer::Singleton(generated)
                        }
                        None => return None,
                    }
                }
                // An interface that names no serializer is serialized polymorphically and an enum is
                // built at the use site, whoever declares them; any other classifier without one has
                // no serializer to reach.
                (None, None) => {
                    let declaration = classifiers.classifier_declaration(classifier)?;
                    match declaration.kind {
                        crate::types::ClassifierDeclarationKind::Interface => {
                            serialization::ExternalSerializer::Polymorphic
                        }
                        // An enum that names no serializer is built at the use site.
                        // kotlinc hands a `@SerialInfo` annotation of the enum or an entry
                        // to the runtime factory, which the published facts cannot rebuild; such
                        // an element stays underivable rather than losing it from the descriptor.
                        crate::types::ClassifierDeclarationKind::Enum => {
                            let entries = classifiers.enum_entries(classifier)?;
                            if carries_serial_info(&annotations)
                                || entries
                                    .iter()
                                    .any(|entry| carries_serial_info(&entry.annotations))
                            {
                                return None;
                            }
                            serialization::plain_enum_serializer(
                                &declaration,
                                &annotations,
                                &entries,
                            )?
                        }
                        _ => return None,
                    }
                }
            };
            if let serialization::ExternalSerializer::Object {
                serial_info_unsupported,
                ..
            } = &mut serializer
            {
                *serial_info_unsupported = carries_serial_info(&annotations);
            }
            if let serialization::ExternalSerializer::Companion {
                companion,
                type_parameters,
                ..
            } = &serializer
            {
                if !classifiers.has_serialization_serializer_accessor(*companion, *type_parameters)
                {
                    return None;
                }
            }
            Some((classifier, serializer))
        })
        .collect()
}

#[cfg(test)]
fn external_classifier_candidates(ir: &IrFile) -> impl Iterator<Item = TypeName> + '_ {
    external_classifier_candidates_with(ir, Vec::new())
}

fn external_classifier_candidates_with(
    ir: &IrFile,
    mut candidates: Vec<Ty>,
) -> impl Iterator<Item = TypeName> + '_ {
    let declared: crate::fx_hash::HashSet<TypeName> =
        ir.classes.iter().map(|class| class.fq_name_id()).collect();
    candidates.extend(
        ir.classes
            .iter()
            .flat_map(|class| class.fields.iter().map(|field| field.ty)),
    );
    // A reified type argument names a classifier the plugin may have to build a serializer for
    // without it appearing as any field's type — `element<JsonElement>("v")` inside a hand-written
    // `KSerializer` is exactly that, and its serializer is the `@Serializable(with = …)` one the
    // dependency declares.
    candidates.extend(
        ir.reified_call_subst
            .values()
            .flat_map(|substitutions| substitutions.iter().map(|(_, ty)| *ty)),
    );
    let mut seen = crate::fx_hash::HashSet::default();
    let mut external = Vec::new();
    for expression in &ir.exprs {
        let crate::ir::IrExpr::PluginPlaceholder {
            plugin: "serialization",
            data,
            types,
            ..
        } = expression
        else {
            continue;
        };
        for &classifier in data {
            if seen.insert(classifier) && !declared.contains(&classifier) {
                external.push(classifier);
            }
        }
        // A planned operation's type operands are what it needs a serializer FOR: the frontend
        // plans `element<JsonElement>("v")` with `JsonElement` here, and nowhere else names it.
        candidates.extend(types.iter().copied());
    }
    while let Some(ty) = candidates.pop() {
        // A type argument carries its own element serializer (`List<Inner>` needs `Inner`'s).
        candidates.extend(ty.non_null().type_args().iter().copied());
        let Some(classifier) = ty.kotlin_class_internal() else {
            continue;
        };
        if !seen.insert(classifier) || declared.contains(&classifier) {
            continue;
        }
        external.push(classifier);
    }
    external.into_iter()
}

/// Runs registered plugins over an `IrFile` phase by phase: all supertypes and declarations at the
/// handoff, then every target realization and body transform in the backend.
#[derive(Default)]
pub struct PluginHost {
    plugins: Vec<Box<dyn IrPlugin>>,
}

impl PluginHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// The runtime functions every registered plugin may call.
    pub fn runtime_requirements(&self) -> Vec<runtime_declarations::RuntimeRequirement> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.runtime_requirements())
            .collect()
    }

    pub fn runtime_overload_requirements(&self) -> Vec<runtime_declarations::RuntimeOverloads> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.runtime_overload_requirements())
            .collect()
    }

    pub fn register(&mut self, plugin: Box<dyn IrPlugin>) {
        class_metadata::assert_disjoint_fields(&self.plugins, plugin.as_ref());
        self.plugins.push(plugin);
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Names of the registered plugins, in run order (introspection / tests).
    pub fn plugin_names(&self) -> Vec<&str> {
        self.plugins.iter().map(|p| p.name()).collect()
    }

    /// Whether a registered plugin [passes the default mask of a transformed library
    /// entry](IrPlugin::passes_transformed_entry_defaults).
    pub fn passes_transformed_entry_defaults(&self, entry: &TransformedEntry<'_>) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.passes_transformed_entry_defaults(entry))
    }

    /// Whether a registered plugin [replaces the calls of `owner`'s dependency
    /// declarations](IrPlugin::replaces_dependency_calls_of).
    pub fn replaces_dependency_calls_of(&self, owner: crate::types::SemanticCallableOwner) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.replaces_dependency_calls_of(owner))
    }

    /// Whether a registered plugin [replaces the calls of the function `name` of
    /// `owner`](IrPlugin::replaces_dependency_function).
    pub fn replaces_dependency_function(
        &self,
        owner: crate::types::SemanticCallableOwner,
        name: &str,
    ) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.replaces_dependency_function(owner, name))
    }

    /// Whether a registered plugin [lowers the inline calls of `owner`'s dependency
    /// functions](IrPlugin::expands_dependency_inline_calls_of).
    pub fn expands_dependency_inline_calls_of(
        &self,
        owner: crate::types::SemanticCallableOwner,
    ) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.expands_dependency_inline_calls_of(owner))
    }

    /// Every registered plugin's [`IrPlugin::sam_with_receiver_annotations`].
    pub fn sam_with_receiver_annotations(&self) -> Vec<TypeName> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.sam_with_receiver_annotations().iter().copied())
            .collect()
    }

    /// Every registered plugin's [`IrPlugin::assignment_annotations`].
    pub fn assignment_annotations(&self) -> Vec<TypeName> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.assignment_annotations().iter().copied())
            .collect()
    }

    /// Every registered plugin's [`IrPlugin::annotation_implications`].
    pub(crate) fn annotation_implications(
        &self,
    ) -> Vec<implied_annotations::AnnotationImplication> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.annotation_implications())
            .collect()
    }

    /// Every registered plugin's [`IrPlugin::no_arg_constructor_annotations`].
    pub fn no_arg_constructor_annotations(&self) -> Vec<TypeName> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.no_arg_constructor_annotations().iter().copied())
            .collect()
    }

    /// Every registered plugin's [`IrPlugin::open_by_default_annotations`].
    pub fn open_by_default_annotations(&self) -> Vec<TypeName> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.open_by_default_annotations().iter().copied())
            .collect()
    }

    pub fn generate_frontend_declarations(
        &self,
        ctx: &FrontendClassContext<'_>,
        members: &mut Vec<FrontendCallable>,
    ) {
        for plugin in &self.plugins {
            plugin.generate_frontend_declarations(ctx, members);
        }
    }

    pub fn publish_frontend_generated_classifiers(
        &self,
        header: &FrontendClassifierHeader<'_>,
        classifiers: &mut Vec<crate::types::GeneratedClassifierFact>,
    ) {
        for plugin in &self.plugins {
            plugin.publish_frontend_generated_classifiers(header, classifiers);
        }
    }

    /// The first plugin selection of a named class's constructor, with every plugin's diagnostics.
    pub fn select_named_class_constructor(
        &self,
        ctx: &FrontendNamedClassContext<'_>,
    ) -> (
        Option<FrontendNamedClassConstruction>,
        Vec<FrontendPluginDiagnostic>,
    ) {
        let mut diagnostics = Vec::new();
        let mut selected = None;
        for plugin in &self.plugins {
            let selection = plugin.select_named_class_constructor(ctx, &mut diagnostics);
            selected = selected.or(selection);
        }
        (selected, diagnostics)
    }

    pub fn check_frontend_class(
        &self,
        ctx: &FrontendClassCheckContext<'_>,
    ) -> Vec<FrontendPluginDiagnostic> {
        let mut diagnostics = Vec::new();
        for plugin in &self.plugins {
            plugin.check_frontend_class(ctx, &mut diagnostics);
        }
        diagnostics
    }

    pub fn declared_serializable_elements(
        &self,
        class: &FrontendDeclaredClass<'_>,
    ) -> Option<crate::types::SerializableClassElements> {
        self.plugins
            .iter()
            .find_map(|plugin| plugin.declared_serializable_elements(class))
    }

    pub fn plan_frontend_expressions(
        &self,
        ctx: &FrontendExpressionContext<'_>,
    ) -> Vec<(crate::ast::ExprId, PluginExpressionPlan)> {
        let mut plans = Vec::new();
        for plugin in &self.plugins {
            plugin.plan_frontend_expressions(ctx, &mut plans);
        }
        plans
    }

    pub fn record_source_facts(
        &self,
        ir: &mut IrFile,
        source: &PluginSourceView<'_>,
        runtime: &mut dyn runtime_declarations::PluginRuntime,
        rejections: &mut Vec<PluginRejection>,
    ) {
        for plugin in &self.plugins {
            plugin.record_source_facts(ir, source, runtime, rejections);
        }
    }

    /// The handoff phase: all supertypes, then all declarations.
    pub fn declare(&self, ir: &mut IrFile, ctx: &PluginContext) {
        for p in &self.plugins {
            p.generate_supertypes(ir, ctx);
        }
        for p in &self.plugins {
            p.generate_declarations(ir, ctx);
        }
    }

    /// The target phase: every declaration's realization, then all body transforms.
    pub fn complete(&self, ir: &mut IrFile, ctx: &PluginContext) {
        for p in &self.plugins {
            p.complete_declarations(ir, ctx);
        }
        for p in &self.plugins {
            p.transform_bodies(ir, ctx);
        }
    }
}

/// The byte offset where 1-based `line` of `text` starts: where a plugin reports a rejected
/// declaration that has no span of its own.
pub(crate) fn line_start(text: &str, line: u32) -> u32 {
    let offset = text
        .match_indices('\n')
        .nth(line.saturating_sub(2) as usize)
        .filter(|_| line > 1)
        .map_or(0, |(index, _)| index + 1);
    offset as u32
}

/// Fill all `IrClass` fields with empty defaults for a synthesized class named by its spelling.
#[cfg(any(test, feature = "test-support"))]
pub fn synthetic_class(fq_name: impl Into<String>) -> crate::ir::IrClass {
    synthetic_class_name(crate::types::type_name(&fq_name.into()))
}

/// Fill all [`crate::ir::IrClass`] fields with empty defaults for an already-resolved classifier.
pub(crate) fn synthetic_class_name(fq_name: crate::types::TypeName) -> crate::ir::IrClass {
    crate::ir::IrClass::synthetic(fq_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrFile;

    #[derive(Default)]
    struct FakeClassifierFacts {
        annotations:
            crate::fx_hash::HashMap<crate::types::TypeName, Vec<crate::types::ResolvedAnnotation>>,
        value_underlyings: crate::fx_hash::HashMap<crate::types::TypeName, Ty>,
        declarations: crate::fx_hash::HashMap<
            crate::types::TypeName,
            crate::types::ClassifierDeclarationFacts,
        >,
        objects: crate::fx_hash::HashSet<crate::types::TypeName>,
    }

    impl crate::types::ClassifierFactSource for FakeClassifierFacts {
        fn classifier_annotations(
            &self,
            classifier: crate::types::TypeName,
        ) -> Option<Vec<crate::types::ResolvedAnnotation>> {
            self.annotations.get(&classifier).cloned()
        }

        fn classifier_value_underlying(&self, classifier: TypeName) -> Option<Ty> {
            self.value_underlyings.get(&classifier).copied()
        }

        fn classifier_declaration(
            &self,
            classifier: TypeName,
        ) -> Option<crate::types::ClassifierDeclarationFacts> {
            self.declarations.get(&classifier).cloned()
        }

        fn classifier_is_object(&self, classifier: TypeName) -> Option<bool> {
            self.objects.contains(&classifier).then_some(true)
        }
    }

    struct TouchPlugin;
    impl IrPlugin for TouchPlugin {
        fn name(&self) -> &str {
            "touch"
        }
        fn generate_declarations(&self, ir: &mut IrFile, _ctx: &PluginContext) {
            ir.add_class(synthetic_class("demo/Generated"));
        }
    }

    #[test]
    fn context_indexes_annotations() {
        let mut ctx = PluginContext::default();
        ctx.class_annotations.insert(
            0,
            vec![
                crate::types::type_name("a/Marker"),
                crate::types::type_name("c/D"),
            ],
        );
        ctx.class_annotations
            .insert(1, vec![crate::types::type_name("b/Marker")]);
        assert_eq!(
            ctx.classes_with(crate::types::type_name("a/Marker")),
            vec![0]
        );
        assert_eq!(
            ctx.classes_with(crate::types::type_name("b/Marker")),
            vec![1]
        );
        assert_eq!(ctx.classes_with(crate::types::type_name("c/D")), vec![0]);
        assert!(ctx.has_annotation(0, crate::types::type_name("c/D")));
        assert!(!ctx.has_annotation(1, crate::types::type_name("c/D")));
    }

    #[test]
    fn serial_info_roles_come_from_resolved_classifier_facts() {
        let stamp = crate::types::type_name("fixtures/SchemaStamp");
        let serial_info = crate::types::type_name("kotlinx/serialization/SerialInfo");
        let mut object = synthetic_class("sample/StampedObject");
        object.applied_annotations =
            crate::ir::DeclarationAnnotations::new(vec![crate::ir::RetainedAnnotation {
                retention: crate::types::AnnotationRetention::Runtime,
                annotation: crate::ir::AppliedAnnotation {
                    source_line: 0,
                    written_order: None,
                    internal: stamp,
                    values: vec![],
                },
                facts: Default::default(),
            }]);
        let mut ir = IrFile::default();
        ir.add_class(object);
        let facts = FakeClassifierFacts {
            annotations: crate::fx_hash::HashMap::from_iter([(
                stamp,
                vec![crate::types::ResolvedAnnotation {
                    annotation: serial_info,
                    arguments: vec![],
                    facts: Default::default(),
                    written: None,
                }],
            )]),
            ..FakeClassifierFacts::default()
        };

        assert_eq!(
            serial_info_annotations(&ir, &facts),
            crate::fx_hash::HashSet::from_iter([stamp])
        );
    }

    #[test]
    fn context_carries_target_type_descriptor_service() {
        fn descriptor(ty: Ty) -> Option<String> {
            (ty == Ty::Int).then(|| "I".to_string())
        }

        assert_eq!(
            PluginContext::default().target_type_descriptor(Ty::Int),
            None
        );
        assert_eq!(
            PluginContext::default()
                .with_target_type_descriptor(descriptor)
                .target_type_descriptor(Ty::Int)
                .as_deref(),
            Some("I")
        );
    }

    #[test]
    fn host_runs_registered_plugins() {
        let mut host = PluginHost::new();
        host.register(Box::new(TouchPlugin));
        let mut ir = IrFile::default();
        host.declare(&mut ir, &PluginContext::default());
        host.complete(&mut ir, &PluginContext::default());
        assert_eq!(ir.classes.len(), 1);
        assert!(ir.classes[0].fq_name_matches("demo/Generated"));
    }

    #[test]
    fn external_value_class_facts_are_exact_and_transitively_shared_with_ir() {
        let local = crate::types::type_name("fixture/LocalId");
        let left = crate::types::type_name("left/Id");
        let right = crate::types::type_name("right/Id");
        let unrelated = crate::types::type_name("other/Id");
        let mut ir = IrFile::default();
        let mut local_class = synthetic_class("fixture/LocalId");
        local_class.is_value = true;
        local_class.fields.push(crate::ir::IrField::new(
            "value".to_string(),
            Ty::obj_name(left),
        ));
        ir.add_class(local_class);
        let mut holder = synthetic_class("fixture/Holder");
        holder.fields.push(crate::ir::IrField::new(
            "id".to_string(),
            Ty::obj_name(local),
        ));
        ir.add_class(holder);
        let facts = FakeClassifierFacts {
            value_underlyings: crate::fx_hash::HashMap::from_iter([
                (left, Ty::obj_name(right)),
                (right, Ty::Int),
                (unrelated, Ty::String),
            ]),
            ..FakeClassifierFacts::default()
        };

        record_external_value_classes(&mut ir, &facts);

        assert_eq!(
            ir.external_value_class_name(left),
            Some(&Ty::obj_name(right))
        );
        assert_eq!(ir.external_value_class_name(right), Some(&Ty::Int));
        assert_eq!(ir.external_value_class_name(local), None);
        assert_eq!(ir.external_value_class_name(unrelated), None);
    }

    #[test]
    fn checked_ir_context_needs_no_source_for_class_or_file_annotations() {
        let retained = |name: &str, values| crate::ir::RetainedAnnotation {
            retention: crate::types::AnnotationRetention::Runtime,
            annotation: crate::ir::AppliedAnnotation {
                source_line: 0,
                written_order: None,
                internal: crate::types::type_name(name),
                values,
            },
            facts: Default::default(),
        };
        let mut ir = IrFile::default();
        let class = ir.add_class(synthetic_class("demo/Record"));
        ir.classes[class as usize].applied_annotations = crate::ir::DeclarationAnnotations::new(
            vec![retained("kotlinx/serialization/Serializable", Vec::new())],
        );
        ir.file_annotations = crate::ir::DeclarationAnnotations::new(vec![retained(
            "kotlinx/serialization/UseContextualSerialization",
            vec![(
                "forClasses".to_string(),
                crate::ir::AnnoValue::Array(vec![crate::ir::AnnoValue::Class(Ty::obj(
                    "demo/External",
                ))]),
            )],
        )]);

        let ctx = PluginContext::from_ir(&ir);
        assert_eq!(
            ctx.classes_with(crate::types::type_name(
                "kotlinx/serialization/Serializable"
            )),
            vec![class]
        );
        assert!(ctx.file_annotation_mentions_canonical_type(
            &ir,
            crate::types::type_name("kotlinx/serialization/UseContextualSerialization"),
            crate::types::type_name("demo/External")
        ));
    }
    /// A classifier named ONLY by a reified type argument is still offered to the external-serializer
    /// map.
    ///
    /// `element<JsonElement>("v")` inside a hand-written `KSerializer` names a dependency type that
    /// is no field's type and appears in no plugin placeholder, so it reached neither candidate
    /// source and the plugin could not build its serializer — which left the reified `element` call
    /// on the splice path, and that refusal bails the whole file.
    #[test]
    fn a_reified_type_argument_is_an_external_classifier_candidate() {
        let mut ir = IrFile::default();
        ir.reified_call_subst.insert(
            7,
            vec![(
                "T".to_owned(),
                Ty::obj("kotlinx/serialization/json/JsonElement"),
            )],
        );
        let candidates: Vec<crate::types::TypeName> = external_classifier_candidates(&ir).collect();
        assert!(
            candidates.contains(&crate::types::type_name(
                "kotlinx/serialization/json/JsonElement"
            )),
            "a reified type argument must be a candidate: {candidates:?}"
        );
    }

    /// The frontend plans `element<JsonElement>("v")` as a plugin operation whose TYPE operand is
    /// the element type; no reified substitution and no name payload carries it. It, and the type
    /// arguments inside it, must still reach the classifier-fact lookup.
    #[test]
    fn a_planned_operation_type_is_an_external_classifier_candidate() {
        let mut ir = IrFile::default();
        ir.add_expr(crate::ir::IrExpr::PluginPlaceholder {
            plugin: "serialization",
            kind: "descriptorElementDefaultBoth",
            exprs: Vec::new(),
            data: Vec::new(),
            types: vec![Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::obj("kotlinx/serialization/json/JsonElement")],
            )],
        });
        let candidates: Vec<crate::types::TypeName> = external_classifier_candidates(&ir).collect();
        assert!(
            candidates.contains(&crate::types::type_name(
                "kotlinx/serialization/json/JsonElement"
            )),
            "a planned operation's type operand must be a candidate: {candidates:?}"
        );
    }

    /// The production provider boundary, not a classifier spelling, decides which serializer a
    /// reified-only dependency type uses. Nest the payload in another user type so this also proves
    /// candidate traversal reaches type arguments rather than consulting only the outer classifier.
    #[test]
    fn reified_only_classifier_uses_its_metadata_named_serializer() {
        let payload = crate::types::type_name("fixtures/ExternalPayload");
        let serializer = crate::types::type_name("fixtures/PayloadCodec");
        let mut ir = IrFile::default();
        ir.reified_call_subst.insert(
            11,
            vec![(
                "Payload".to_owned(),
                Ty::obj_args("fixtures/Envelope", &[Ty::obj_name(payload)]),
            )],
        );
        let annotations = FakeClassifierFacts {
            annotations: crate::fx_hash::HashMap::from_iter([(
                payload,
                vec![crate::types::ResolvedAnnotation {
                    annotation: crate::types::type_name(serialization::SERIALIZABLE_FQ),
                    arguments: vec![(
                        "with".to_owned(),
                        crate::types::AnnotationValue::Class(Ty::obj_name(serializer)),
                    )],
                    facts: Default::default(),
                    written: None,
                }],
            )]),
            objects: crate::fx_hash::HashSet::from_iter([serializer]),
            ..FakeClassifierFacts::default()
        };

        let resolved = external_serializers(&ir, &annotations, Vec::new());

        assert_eq!(
            resolved,
            crate::fx_hash::HashMap::from_iter([(
                payload,
                serialization::ExternalSerializer::Singleton(serializer)
            )])
        );
        let context = PluginContext::default().with_external_serializers(resolved);
        assert_eq!(
            context.external_serializer(payload),
            Some(&serialization::ExternalSerializer::Singleton(serializer))
        );
        assert_eq!(
            context.external_serializer(crate::types::type_name("fixtures/Envelope")),
            None
        );
    }

    #[test]
    fn external_object_with_serial_info_is_marked_unsupported() {
        let object = crate::types::type_name("fixtures/Singleton");
        let payload = crate::types::type_name("fixtures/Payload");
        let mut ir = IrFile::default();
        let mut holder = synthetic_class("fixtures/Holder");
        holder.fields.push(crate::ir::IrField::new(
            "value".to_owned(),
            Ty::obj_name(object),
        ));
        ir.add_class(holder);
        let facts = FakeClassifierFacts {
            annotations: crate::fx_hash::HashMap::from_iter([
                (
                    object,
                    vec![
                        crate::types::ResolvedAnnotation {
                            annotation: crate::types::type_name(serialization::SERIALIZABLE_FQ),
                            arguments: Vec::new(),
                            facts: Default::default(),
                            written: None,
                        },
                        crate::types::ResolvedAnnotation {
                            annotation: payload,
                            arguments: vec![(
                                "value".to_owned(),
                                crate::types::AnnotationValue::string("kept"),
                            )],
                            facts: Default::default(),
                            written: None,
                        },
                    ],
                ),
                (
                    payload,
                    vec![crate::types::ResolvedAnnotation {
                        annotation: crate::types::type_name("kotlinx/serialization/SerialInfo"),
                        arguments: Vec::new(),
                        facts: Default::default(),
                        written: None,
                    }],
                ),
            ]),
            declarations: crate::fx_hash::HashMap::from_iter([(
                object,
                crate::types::ClassifierDeclarationFacts {
                    kind: crate::types::ClassifierDeclarationKind::Object,
                    is_abstract: false,
                    is_sealed: false,
                    own_type_parameter_count: 0,
                    companion: None,
                    qualified_name: Some(Box::from("fixtures.Singleton")),
                    source: false,
                },
            )]),
            ..FakeClassifierFacts::default()
        };

        assert_eq!(
            external_serializers(&ir, &facts, Vec::new()).get(&object),
            Some(&serialization::ExternalSerializer::Object {
                serial_name: crate::kt_string::KtString::from("fixtures.Singleton"),
                serial_info_unsupported: true,
            })
        );
    }

    #[test]
    fn an_external_object_with_unavailable_annotation_facts_fails_closed() {
        let object = crate::types::type_name("fixtures/Singleton");
        let unknown = crate::types::type_name("fixtures/UnknownMarker");
        let serializable = crate::types::type_name(serialization::SERIALIZABLE_FQ);
        let mut ir = IrFile::default();
        let mut holder = synthetic_class("fixtures/Holder");
        holder.fields.push(crate::ir::IrField::new(
            "value".to_owned(),
            Ty::obj_name(object),
        ));
        ir.add_class(holder);
        let facts = FakeClassifierFacts {
            annotations: crate::fx_hash::HashMap::from_iter([
                (
                    object,
                    vec![
                        crate::types::ResolvedAnnotation {
                            annotation: serializable,
                            arguments: Vec::new(),
                            facts: Default::default(),
                            written: None,
                        },
                        crate::types::ResolvedAnnotation {
                            annotation: unknown,
                            arguments: Vec::new(),
                            facts: Default::default(),
                            written: None,
                        },
                    ],
                ),
                (serializable, Vec::new()),
            ]),
            declarations: crate::fx_hash::HashMap::from_iter([(
                object,
                crate::types::ClassifierDeclarationFacts {
                    kind: crate::types::ClassifierDeclarationKind::Object,
                    is_abstract: false,
                    is_sealed: false,
                    own_type_parameter_count: 0,
                    companion: None,
                    qualified_name: Some(Box::from("fixtures.Singleton")),
                    source: false,
                },
            )]),
            ..FakeClassifierFacts::default()
        };

        assert_eq!(
            external_serializers(&ir, &facts, Vec::new()).get(&object),
            Some(&serialization::ExternalSerializer::Object {
                serial_name: crate::kt_string::KtString::from("fixtures.Singleton"),
                serial_info_unsupported: true,
            })
        );
    }

    /// A type the module DECLARES is not external, however it is named.
    #[test]
    fn a_declared_classifier_is_not_an_external_candidate() {
        let mut ir = IrFile::default();
        ir.add_class(synthetic_class("demo/Own"));
        ir.reified_call_subst
            .insert(7, vec![("T".to_owned(), Ty::obj("demo/Own"))]);
        let candidates: Vec<crate::types::TypeName> = external_classifier_candidates(&ir).collect();
        assert!(
            !candidates.contains(&crate::types::type_name("demo/Own")),
            "a declared classifier must not be external: {candidates:?}"
        );
    }
}
