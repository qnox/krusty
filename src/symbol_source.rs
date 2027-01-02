//! `SymbolSource` — the federatable seam shared by every provider of declarations.
//!
//! A source answers one arg-independent question: what declarations occupy `(namespace, name)`.
//! A namespace is always explicit: either a package (including [`TypeName::ROOT`] for the default
//! package) or a classifier. The leaf stays textual because most probes are callable names, not
//! classifier identities, and a miss must not add an arbitrary leaf to the global type-name tree. The
//! returned record contains both Kotlin declaration namespaces at that key: classifier metadata and
//! callable signatures. Both the current module and compiled libraries implement this same lookup.
//!
//! Sources COMPOSE: a [`CompositeSource`] holds an ordered list of children and is itself a
//! `SymbolSource`, so `[current module, sibling modules, stdlib, extra jars]` federate uniformly.
//! Classifiers use first-source-wins precedence; callable overloads from every contributing source are
//! collected together and selected later by [`crate::symbol_resolver::SymbolResolver`].

pub use crate::libraries::ClassifierAccess;
pub use crate::libraries::ClassifierDeclarationKey;
use crate::libraries::{Callables, FunctionSet, LibraryType, PropertySet, ResolvedSymbols};
use crate::types::{Ty, TypeName};

/// Call conventions that kotlinc's frontend plugins configure with annotations. Each list holds
/// the qualified identities of the annotation classes the compilation names for that plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnnotationConventions {
    /// sam-with-receiver: an interface carrying one directly converts a lambda with its abstract
    /// method's first parameter as the receiver.
    pub sam_with_receiver: Vec<TypeName>,
    /// assignment: an assignment to a `val` property whose type's class, or one of its supertypes,
    /// carries one calls `assign` with the assigned value.
    pub assignment: Vec<TypeName>,
}

/// The conventions of a compilation that configures none.
pub static NO_ANNOTATION_CONVENTIONS: AnnotationConventions = AnnotationConventions {
    sam_with_receiver: Vec::new(),
    assignment: Vec::new(),
};

impl AnnotationConventions {
    pub fn is_empty(&self) -> bool {
        self.sam_with_receiver.is_empty() && self.assignment.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SymbolNamespace {
    /// A package namespace. [`TypeName::ROOT`] represents the default package; it is not absence.
    Package(TypeName),
    /// A classifier namespace, used by nested classifiers and member callables alike.
    Classifier(TypeName),
}

impl SymbolNamespace {
    pub fn name(self) -> TypeName {
        match self {
            Self::Package(name) | Self::Classifier(name) => name,
        }
    }

    /// Written extensions belong to the declaration's package. A companion block's own
    /// declarations belong to the owning classifier.
    pub(crate) fn publishes_top_level_callable(
        self,
        package: TypeName,
        companion_block_owner: Option<TypeName>,
    ) -> bool {
        self == companion_block_owner.map_or(Self::Package(package), Self::Classifier)
    }

    /// Decompose a classifier identity into its semantic namespace and final source segment. A
    /// top-level classifier always has a package namespace, including `Package(TypeName::ROOT)`;
    /// a nested classifier has its immediate classifier as namespace.
    pub fn classifier_key(internal: TypeName) -> (Self, &'static str) {
        // A declaration edge owns the complete source segment, including literal dollars. Names
        // without that evidence retain the legacy encoded-name decomposition below.
        if let Some(owner) = internal.exact_nested_owner() {
            let segment = internal
                .nested_segment_within(owner)
                .expect("an exact classifier owner retains its complete nested segment");
            return (Self::Classifier(owner), segment);
        }
        internal.nested_owner().map_or_else(
            || (Self::Package(internal.namespace()), internal.segment_ref()),
            |owner| (Self::Classifier(owner), internal.nested_segment_ref()),
        )
    }

    /// Read an already-interned classifier child at this namespace without interning a miss.
    pub fn existing_classifier(self, name: &str) -> Option<TypeName> {
        match self {
            Self::Package(package) => crate::types::existing_type_name_child(package, name),
            Self::Classifier(owner) => crate::types::existing_type_name_nested_child(owner, name),
        }
    }
}

/// A protected member of a superclass's companion object, as a subclass uses it.
#[derive(Clone, Copy)]
pub struct CompanionMember<'a> {
    /// The superclass whose companion declares the member.
    pub outer: TypeName,
    pub declaration: CompanionMemberDeclaration<'a>,
    /// Whether a static field exposes the member (`AllowAccessToProtectedFieldFromSuperCompanion`):
    /// a `const` or `@JvmField` property. A static method (`@JvmStatic`) always does.
    pub fields_exposed: bool,
}

/// Exposure evidence for exactly the member selected by the checker.
#[derive(Clone, Copy)]
pub enum CompanionMemberDeclaration<'a> {
    Source {
        annotations: &'a [TypeName],
        is_const: bool,
    },
    Dependency(crate::fir::ExternalCallableId),
}

/// A provider's builtin implementation facts by the member they were derived for. A fact is a
/// function of the provider's declarations alone, so the memo lives exactly as long as the provider
/// and a checked unit only looks it up. The member's owner and name are determined by its identity.
#[derive(Default)]
pub struct BuiltinImplementationMemo {
    facts: crate::worker_cells::SharedCell<
        crate::fx_hash::HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
    >,
}

impl BuiltinImplementationMemo {
    /// The fact recorded for `identity`, from `compute` on its first request. `compute` reads the
    /// provider and may reenter the memo for another identity, so no borrow is held across it.
    pub(crate) fn get_or_compute(
        &self,
        identity: crate::fir::ExternalCallableId,
        compute: impl FnOnce() -> Box<[crate::fir::BuiltinImplementation]>,
    ) -> Box<[crate::fir::BuiltinImplementation]> {
        if let Some(facts) = self.facts.borrow().get(&identity) {
            return facts.clone();
        }
        let facts = compute();
        self.facts.borrow_mut().insert(identity, facts.clone());
        facts
    }
}

/// A provider's class member overrides by the class they were derived for, kept as
/// [`BuiltinImplementationMemo`] keeps its facts.
#[derive(Default)]
pub struct ClassMemberOverrideMemo {
    facts: crate::worker_cells::SharedCell<
        crate::fx_hash::HashMap<TypeName, Box<[crate::fir::ClassMemberOverride]>>,
    >,
}

impl ClassMemberOverrideMemo {
    /// The overrides recorded for `class`, from `compute` on its first request. No borrow is held
    /// while `compute` reads the provider.
    pub(crate) fn get_or_compute(
        &self,
        class: TypeName,
        compute: impl FnOnce() -> Box<[crate::fir::ClassMemberOverride]>,
    ) -> Box<[crate::fir::ClassMemberOverride]> {
        if let Some(facts) = self.facts.borrow().get(&class) {
            return facts.clone();
        }
        let facts = compute();
        self.facts.borrow_mut().insert(class, facts.clone());
        facts
    }
}

/// The view of a hierarchy's members a caller wants.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum HierarchyMemberView {
    /// What a call can select: HIDDEN-deprecated callables are absent.
    CallCandidates,
    /// Every declaration, which override validation consumes.
    Declarations,
}

/// One member family's identity apart from its name: the receiver it is read from, the view of it
/// the caller wants, and the one source setting its normalization depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FamilyKey {
    receiver: Ty,
    view: HierarchyMemberView,
    precise_flexible_lower: bool,
}

/// The normalized member families of one stable source unit, by receiver, view and name.
///
/// A family is a function of the source's declarations alone, so a caller that owns a source which
/// cannot change for the memo's lifetime can read it once and share the answer. Callers hold the
/// family behind an [`std::sync::Arc`] and clone only the declarations they keep. The memo never outlives the
/// frozen source that owns it, and no borrow is held while a family is computed, because computing
/// one reads the families of the classifiers it overrides.
#[derive(Default)]
pub struct HierarchyMemberMemo {
    families: crate::worker_cells::SharedCell<
        crate::fx_hash::HashMap<
            FamilyKey,
            crate::fx_hash::HashMap<String, std::sync::Arc<Callables>>,
        >,
    >,
}

impl HierarchyMemberMemo {
    pub(crate) fn get_or_compute(
        &self,
        receiver: Ty,
        view: HierarchyMemberView,
        precise_flexible_lower: bool,
        name: &str,
        compute: impl FnOnce() -> Callables,
    ) -> std::sync::Arc<Callables> {
        let key = FamilyKey {
            receiver,
            view,
            precise_flexible_lower,
        };
        if let Some(family) = self
            .families
            .borrow()
            .get(&key)
            .and_then(|names| names.get(name))
        {
            return family.clone();
        }
        let family = std::sync::Arc::new(compute());
        self.families
            .borrow_mut()
            .entry(key)
            .or_default()
            .insert(name.to_owned(), family.clone());
        family
    }
}

/// The state one compilation's consumers share through its symbol source, which the resolver owns
/// and the source only keeps alive: the slot holds a value of one type the first caller chose.
#[derive(Default)]
pub struct SharedCompilationState(std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>>);

impl SharedCompilationState {
    /// Run `with` on the state, `T::default()` before the first use. A failed use discards the state,
    /// so the next use starts again from a default, and a use that re-enters starts from a default
    /// of its own.
    pub(crate) fn read<T: Default + Send + 'static, E, R>(
        &self,
        with: impl FnOnce(&mut T) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .and_then(|state| state.downcast::<T>().ok())
            .unwrap_or_default();
        let result = with(&mut state);
        if result.is_ok() {
            *self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(state);
        }
        result
    }
}

/// Subtype answers between ground types over one stable source unit.
///
/// Whether one type is a subtype of another is a function of the source's declarations when
/// neither type mentions a type parameter, an inference variable or a capture: those read bounds
/// the asking resolver holds, so their answers are never kept. Override matching compares every
/// pair of a member family's inputs this way, and the same pairs return for each normalization.
#[derive(Default)]
pub struct GroundSubtypeMemo {
    answers: std::cell::RefCell<crate::fx_hash::HashMap<(Ty, Ty, bool), bool>>,
}

impl GroundSubtypeMemo {
    /// Whether `sub` is a subtype of `sup` under the source's flexible-lower setting, from
    /// `compute` on the first request. No borrow is held while it runs.
    pub(crate) fn get_or_compute(
        &self,
        sub: Ty,
        sup: Ty,
        precise_flexible_lower: bool,
        compute: impl FnOnce() -> bool,
    ) -> bool {
        let key = (sub, sup, precise_flexible_lower);
        if let Some(answer) = self.answers.borrow().get(&key) {
            return *answer;
        }
        let answer = compute();
        self.answers.borrow_mut().insert(key, answer);
        answer
    }

    /// Whether both sides are ground, so the answer depends on the source alone.
    pub(crate) fn admits(sub: Ty, sup: Ty) -> bool {
        let ground = |ty: Ty| !ty.mentions_ty_param() && !ty.mentions_capture();
        ground(sub) && ground(sup)
    }

    #[cfg(test)]
    pub(crate) fn recorded(&self, sub: Ty, sup: Ty) -> Option<bool> {
        self.answers.borrow().get(&(sub, sup, false)).copied()
    }
}

/// The memos a provider keeps for its lifetime. They are functions of its declarations and
/// settings alone, so every setting change resets them together through one path.
#[derive(Default)]
pub struct ProviderMemos {
    pub(crate) builtin_implementations: BuiltinImplementationMemo,
    pub(crate) class_member_overrides: ClassMemberOverrideMemo,
    pub(crate) hierarchy_members: HierarchyMemberMemo,
    pub(crate) declaration_walks: ProviderMemoSlot,
}

/// A memo a later stage keeps for a provider's lifetime. The stage chooses its type; the provider
/// only keeps it alive, and resets it with its other memos.
#[derive(Default)]
pub struct ProviderMemoSlot(std::sync::OnceLock<Box<dyn std::any::Any + Send + Sync>>);

impl ProviderMemoSlot {
    /// The memo, `T::default()` before the first use.
    pub(crate) fn get<T: Default + Send + Sync + 'static>(&self) -> &T {
        self.0
            .get_or_init(|| Box::new(T::default()))
            .downcast_ref()
            .expect("one stage keeps one type of memo in a slot")
    }
}

/// A provider of declarations — a module's AST or a compiled library. The arg-independent metadata
/// surface that federates across sources; arg-dependent selection/binding lives above (the resolver).
pub trait SymbolSource {
    /// Where the body walk keeps what each declaration contributes, for a provider whose
    /// declarations are fixed for its lifetime. A source that combines others has none.
    fn declaration_walk_memo(&self) -> Option<&ProviderMemoSlot> {
        None
    }

    /// The provider's memo of builtin implementation facts, for a provider whose declarations are
    /// fixed for its lifetime. A source that combines others, or whose declarations change, has none.
    fn builtin_implementation_memo(&self) -> Option<&BuiltinImplementationMemo> {
        None
    }

    /// The provider's memo of the supertype members its classes override. A provider whose library
    /// bodies common IR never expands has none: no call in IR names a supertype's member where the
    /// class is known, so nothing records the overrides.
    fn class_member_override_memo(&self) -> Option<&ClassMemberOverrideMemo> {
        None
    }

    /// The builtin types the `@kotlin.NumericClass` classifier `internal` names as its
    /// actualizations, or `None` when it is no such class. A provider that keeps classifier
    /// annotations elsewhere than [`LibraryType::annotations`] overrides this.
    fn numeric_class_actualizations(&self, internal: TypeName) -> Option<Vec<Ty>> {
        crate::numeric_class::actualizations_of(&self.classifier(internal)?.annotations)
    }

    /// The checked KLIB body graph of this compilation, extended by each consumer that needs the
    /// facts of the bodies its roots reach. A source with none checks a graph for each request.
    fn checked_klib_body_graph(&self) -> Option<&SharedCompilationState> {
        None
    }

    /// Bind the references of the serialized tree declaring `identity`, and of its prepared-inline
    /// copy, when the checked body graph reaches that body, so that lowering only looks the
    /// bindings up. A source that serializes no dependency bodies binds nothing.
    fn bind_klib_body_references(&self, _identity: &crate::libraries::KlibDependencyCallable) {}

    /// `+PreciseSimplificationToFlexibleLowerConstraint` for the file this source is checking.
    /// A library or module source has no file, so the constraint keeps its ordinary shape.
    fn precise_flexible_lower_constraint(&self) -> bool {
        false
    }

    /// Whether the platform passes the one argument of this collection declaration erased, so a
    /// call asserts no argument (`Map.get(key)`, `Collection.contains(element)`). A source that
    /// knows no such platform signature leaves every argument checked.
    fn erases_collection_argument(
        &self,
        _declaration: &crate::types::OverriddenDeclaration,
    ) -> bool {
        false
    }

    /// The selected declaration record's own name, addressed by an already-bound declaration key.
    /// `None` means this source has no such declaration; `Some(None)` means its selected record
    /// has unknown name evidence and must shadow later sources. This projects the same normalized
    /// classifier/alias records as `symbols`, without decomposing the identity or selecting an
    /// alias's expansion target. Ordinary and alias keys stay distinct even when their flattened
    /// identities coincide. This is not a source-name binding operation. Every source publishing
    /// classifier declarations implements this projection; the default is only for empty sources.
    fn classifier_declaration_name(
        &self,
        _declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        None
    }

    /// Core projection of the classifier half of [`Self::symbols`]. Providers must not override this;
    /// they answer identity queries through [`Self::declared_classifier`].
    fn classifier(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        let mut current = internal;
        let mut passed = Vec::new();
        while let Some(target) = self.actualized_expect(current) {
            // A recursive actual typealias names itself: there is no classifier to find.
            if target == current {
                return None;
            }
            // Actual typealiases of sibling fragments can name each other's `expect` class. A
            // source that sees both keeps the declaration it asked about.
            if passed.contains(&target) {
                return self.declared_classifier(internal);
            }
            passed.push(current);
            current = target;
        }
        self.declared_classifier(current)
    }

    /// The classifier declared at an already-resolved identity. A typealias occupies its source key
    /// but names its expanded classifier. Asking for the alias declaration's synthetic-looking child
    /// identity must not turn that spelling into a real classifier: callers of this identity API
    /// have already resolved the declaration.
    ///
    /// A provider may override this only to answer from a memo keyed by the identity; the answer
    /// must equal this projection of [`Self::classifier_symbols`].
    fn declared_classifier(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        let (namespace, name) = SymbolNamespace::classifier_key(internal);
        let facet = self.classifier_symbols(namespace, name);
        facet.declared_at(internal)
    }

    /// The classifier half of [`Self::symbols`] for one `(namespace, name)` key. A query that reads
    /// only the classifier (an import or qualifier probe, a hierarchy walk) asks here so a provider
    /// can skip the key's callables; [`Self::symbols`] must report this same facet. The default
    /// projects the full record, which is correct for a provider with nothing to skip.
    fn classifier_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        std::sync::Arc::new(self.symbols(namespace, name).classifier_facet())
    }

    /// The declaration at an already-resolved hierarchy identity. A platform superclass
    /// can implement a common expect member without being in the common source-name scope.
    /// This operation is only for walking those checked supertype edges.
    fn classifier_for_hierarchy(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        self.classifier(internal)
    }

    /// The classifier an `expect` classifier `internal` stands for in the source this provider
    /// resolves for: the target of the `actual typealias` actualizing it, where that source sees
    /// the alias. A common source sees no alias and types the `expect` classifier as its own.
    fn actualized_expect(&self, _internal: TypeName) -> Option<TypeName> {
        None
    }

    /// An applied nominal hierarchy edge in this provider's source view. The hierarchy
    /// declaration can change across fragments even when the input type is identical.
    fn project_nominal_supertypes(&self, ty: Ty) -> Option<Vec<Ty>> {
        let classifier = self.classifier_for_hierarchy(ty.kotlin_class_internal()?)?;
        Some(crate::symbol_resolver::projected_supertypes(
            self,
            &classifier,
            ty,
        ))
    }

    /// Whether `name` is a package directly inside `parent` in this source.
    ///
    /// A Kotlin reference is resolved one segment at a time, and each prefix denotes a package, a
    /// classifier, or nothing. Classifiers are carried by [`Self::symbols`]; packages are the one
    /// namespace fact not representable by a declaration record,
    /// without which a fully-qualified reference (`java.util.ArrayList`, `pkg.topLevelFun()`) has no
    /// way to know that its leading segments are a package rather than an unresolved name. Intermediate
    /// packages that declare nothing themselves must answer `true`. Empty default — a source with no
    /// package namespace of its own contributes nothing to the walk.
    fn package_exists(&self, _parent: TypeName, _name: &str) -> bool {
        false
    }

    /// `name` on `owner` was withheld because its `@SinceKotlin` is newer than this compilation's
    /// API level. The declaration is already absent from candidates; diagnostics use this only to
    /// omit the receiver type from `UNRESOLVED_REFERENCE`, which is what kotlinc does when the
    /// applicable callable was removed before selection.
    fn api_withheld_callable(&self, _owner: TypeName, _name: &str) -> bool {
        false
    }

    /// How this platform treats a subclass's use of a protected member of its superclass's
    /// companion object. `None` means the platform places no restriction on it; `Some(exposed)`
    /// says whether the member is also a static member of the superclass, the only form the
    /// platform supports.
    fn companion_protected_member_exposure(&self, _member: CompanionMember<'_>) -> Option<bool> {
        None
    }

    /// Whether the source this provider resolves for sees a callable it published. A refined
    /// common fragment does not see what only a platform fragment refining it declares, members of
    /// an `actual` class included; every other provider sees all it publishes.
    fn sees_function(&self, _function: &crate::libraries::FunctionInfo) -> bool {
        true
    }

    /// Whether the source this provider resolves for sees a property it published. See
    /// [`Self::sees_function`].
    fn sees_property(&self, _property: &crate::libraries::PropertyInfo) -> bool {
        true
    }

    /// Return the complete declaration record for one `(namespace, name)` key. This is the sole
    /// declaration API. `Package(TypeName::ROOT)` is the default package. Providers may map the key to
    /// an already-interned classifier, but must not intern it merely because it was probed. Parallel
    /// classifier/member/visibility queries whose answers can disagree with this record must not be
    /// exposed.
    fn symbols(&self, _namespace: SymbolNamespace, _name: &str) -> std::sync::Arc<ResolvedSymbols> {
        std::sync::Arc::new(ResolvedSymbols::default())
    }

    /// What this provider realizes an already-selected dependency callable as.
    ///
    /// The identity is opaque and this provider assigned it, so only this provider can answer. A
    /// backend holds the identity through checking and lowering and asks here when it finally has
    /// to emit something, rather than carrying a provider's own spelling around. The default
    /// answers nothing, for a source that publishes no dependency declarations.
    fn external_callable(
        &self,
        _identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        None
    }

    /// The receiver-first holder static `dispatch_interface` republishes the already-selected
    /// default `identity` as, when that interface is not the one declaring it. The default
    /// answers nothing, for a source whose interfaces republish nothing.
    fn republished_default_holder(
        &self,
        _dispatch_interface: TypeName,
        _identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::NonvirtualCallRealization> {
        None
    }

    /// The class contract of `classifier`, when this provider published that class. A singleton
    /// edge's class is the singleton it dispatches to, and this is how the edge learns it.
    fn klib_body_class_contract(
        &self,
        _classifier: TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        None
    }

    /// Whether this provider's library metadata declares the class `classifier`. A class only a
    /// library's serialized IR declares (one a compiler plugin added) is not published by any
    /// provider, so its serialized declaration is its one contract.
    fn publishes_klib_class(&self, _classifier: TypeName) -> bool {
        false
    }

    /// Normalize the declaration named by one exact module-qualified KLIB identity.
    ///
    /// Dependency support lowering uses this only after its producer graph resolved a serialized
    /// call to `identity`. It is not a source lookup: providers without that exact serialized
    /// declaration answer nothing, and no package or callable spelling is consulted.
    fn external_callable_by_dependency(
        &self,
        _identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        crate::fir::ExternalCallableId,
        crate::libraries::ExternalCallableRealization,
    )> {
        None
    }

    /// The serialized functions the target's C runtime calls: those a library exports with
    /// `@ExportForCppRuntime` under a symbol the runtime references. Nothing in Kotlin calls them,
    /// so they are roots of the program, as Kotlin/Native keeps every such export.
    fn runtime_export_roots(&self) -> Vec<crate::libraries::KlibDependencyCallable> {
        Vec::new()
    }

    /// The serialized declarations the member `identity` overrides, linked as the program links
    /// them. A provider without serialized bodies answers none.
    fn klib_overridden_callables(
        &self,
        _identity: &crate::libraries::KlibDependencyCallable,
    ) -> Vec<crate::libraries::KlibDependencyCallable> {
        Vec::new()
    }

    /// Whether this exact serialized declaration belongs to the compilation-selected platform
    /// stdlib. Dependency-body support may realize stdlib wrappers, but never re-emit an ordinary
    /// dependency module's source implementation merely because its body reaches an intrinsic.
    fn is_platform_stdlib_dependency(
        &self,
        _identity: &crate::libraries::KlibDependencyCallable,
    ) -> bool {
        false
    }

    /// The same, for a dependency PROPERTY: its semantic name and the physical accessors this
    /// provider interned for it.
    fn external_property(
        &self,
        _identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        None
    }

    /// The upper semantic face paired with a platform type's retained lower bound.
    /// This is a relation over resolved identities, not a declaration lookup: core inference must
    /// not reconstruct platform-specific flexible pairs from classifier spellings.
    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        lower
    }

    /// Every declared upper bound of type variable `name` (`where T : A, T : B` declares both),
    /// empty for a variable declared without one. `None` for a variable the provider does not
    /// declare.
    fn type_variable_bounds(&self, _name: &str) -> Option<Vec<Ty>> {
        None
    }

    /// Exact singleton classifier generated by the serialization plugin for `classifier`, when the
    /// provider retained that declaration relationship.
    fn generated_serializer_singleton(&self, _classifier: TypeName) -> Option<TypeName> {
        None
    }

    /// The serial elements a dependency's `@Serializable` class publishes for subclasses compiled
    /// apart from it; see [`crate::types::ClassifierFactSource::serializable_class_elements`].
    fn serializable_class_elements(
        &self,
        _classifier: TypeName,
    ) -> Option<crate::types::SerializableClassElements> {
        None
    }

    /// The entries of the enum `classifier` with the annotations each declaration states; see
    /// [`crate::types::ClassifierFactSource::enum_entries`].
    fn enum_entries(&self, _classifier: TypeName) -> Option<Vec<crate::types::EnumEntryFacts>> {
        None
    }

    /// The annotation-configured call conventions the compilation's frontend plugins select. A
    /// compilation fact, published by the current-module provider.
    fn annotation_conventions(&self) -> &AnnotationConventions {
        &NO_ANNOTATION_CONVENTIONS
    }

    /// The memo of this source's hierarchy member families, for a source whose declarations cannot
    /// change while the memo lives (a stable source unit). A source that can change has none, and
    /// every family is computed afresh.
    fn hierarchy_member_memo(&self) -> Option<&HierarchyMemberMemo> {
        None
    }

    /// The memo of this source's ground subtype answers, for a source whose declarations cannot
    /// change while the memo lives (a stable source unit). A source that can change has none.
    fn ground_subtype_memo(&self) -> Option<&GroundSubtypeMemo> {
        None
    }

    /// Whether `companion` declares the exact serialization-plugin accessor shape. This reads a
    /// normalized callable record; consumers never infer the method merely from the owner's kind.
    fn has_serialization_serializer_accessor(
        &self,
        companion: TypeName,
        type_parameters: usize,
    ) -> bool {
        self.symbols(SymbolNamespace::Classifier(companion), "serializer")
            .callables
            .functions()
            .iter()
            .any(|function| {
                let serializer = crate::types::type_name("kotlinx/serialization/KSerializer");
                function.callable.params.len() == type_parameters
                    && function.callable.ret.non_null().kotlin_class_internal() == Some(serializer)
                    && function.callable.params.iter().all(|parameter| {
                        parameter.non_null().kotlin_class_internal() == Some(serializer)
                    })
            })
    }
}

mod actualization;
pub(crate) use actualization::realized_classifier;

#[cfg(test)]
pub(crate) mod declaration_names_tests;

/// An ordered federation of sources — itself a [`SymbolSource`], so it nests. Earlier children win:
/// Callables concatenate in order (each overload keeps its own origin); the classifier comes from the
/// first/earliest contributor on a name clash. Holds children by REFERENCE so a resolver can federate the
/// borrowed live sources (the current module over the classpath) without allocation or moving them.
#[derive(Default)]
pub struct CompositeSource<'a> {
    children: Vec<&'a dyn SymbolSource>,
    numeric_classes: bool,
}

impl<'a> CompositeSource<'a> {
    /// Build a composite from sources in PRECEDENCE order (first shadows later).
    pub fn new(children: Vec<&'a dyn SymbolSource>) -> Self {
        CompositeSource {
            children,
            numeric_classes: false,
        }
    }

    /// Report `@kotlin.NumericClass` classes when this view uses the release's conversion rules.
    pub fn with_numeric_classes(mut self, enabled: bool) -> Self {
        self.numeric_classes = enabled;
        self
    }

    /// Append a source at the lowest precedence (consulted last).
    pub fn push(&mut self, source: &'a dyn SymbolSource) {
        self.children.push(source);
    }
}

impl SymbolSource for CompositeSource<'_> {
    fn numeric_class_actualizations(&self, internal: TypeName) -> Option<Vec<Ty>> {
        if !self.numeric_classes {
            return None;
        }
        self.children
            .iter()
            .find(|child| {
                child.declared_classifier(internal).is_some()
                    || child.numeric_class_actualizations(internal).is_some()
            })
            .and_then(|child| child.numeric_class_actualizations(internal))
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        self.children
            .iter()
            .find_map(|child| child.classifier_declaration_name(declaration))
    }

    /// A package exists if ANY source declares it — packages are a union across the module and the
    /// classpath, not a shadowing lookup: the same package name legitimately holds declarations from
    /// both, and a qualifier walk must be able to continue through either.
    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        self.children.iter().any(|c| c.package_exists(parent, name))
    }

    fn api_withheld_callable(&self, owner: TypeName, name: &str) -> bool {
        self.children
            .iter()
            .any(|child| child.api_withheld_callable(owner, name))
    }

    fn erases_collection_argument(
        &self,
        declaration: &crate::types::OverriddenDeclaration,
    ) -> bool {
        self.children
            .iter()
            .any(|child| child.erases_collection_argument(declaration))
    }

    fn companion_protected_member_exposure(&self, member: CompanionMember<'_>) -> Option<bool> {
        self.children
            .iter()
            .find_map(|child| child.companion_protected_member_exposure(member))
    }

    fn actualized_expect(&self, internal: TypeName) -> Option<TypeName> {
        self.children
            .iter()
            .find_map(|child| child.actualized_expect(internal))
    }

    fn classifier_for_hierarchy(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        let internal = self.actualized_expect(internal).unwrap_or(internal);
        self.children
            .iter()
            .find_map(|child| child.classifier_for_hierarchy(internal))
    }

    fn sees_function(&self, function: &crate::libraries::FunctionInfo) -> bool {
        self.children
            .iter()
            .all(|child| child.sees_function(function))
    }

    fn sees_property(&self, property: &crate::libraries::PropertyInfo) -> bool {
        self.children
            .iter()
            .all(|child| child.sees_property(property))
    }

    fn generated_serializer_singleton(&self, classifier: TypeName) -> Option<TypeName> {
        self.children
            .iter()
            .find_map(|child| child.generated_serializer_singleton(classifier))
    }

    fn serializable_class_elements(
        &self,
        classifier: TypeName,
    ) -> Option<crate::types::SerializableClassElements> {
        self.children
            .iter()
            .find_map(|child| child.serializable_class_elements(classifier))
    }

    fn enum_entries(&self, classifier: TypeName) -> Option<Vec<crate::types::EnumEntryFacts>> {
        self.children
            .iter()
            .find_map(|child| child.enum_entries(classifier))
    }

    fn annotation_conventions(&self) -> &AnnotationConventions {
        self.children
            .iter()
            .map(|child| child.annotation_conventions())
            .find(|conventions| !conventions.is_empty())
            .unwrap_or(&NO_ANNOTATION_CONVENTIONS)
    }

    /// Only the child that assigned `identity` answers for it; the module's own declarations
    /// assign none.
    fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        self.children
            .iter()
            .find_map(|child| child.external_callable(identity))
    }

    fn republished_default_holder(
        &self,
        dispatch_interface: TypeName,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::NonvirtualCallRealization> {
        self.children
            .iter()
            .find_map(|child| child.republished_default_holder(dispatch_interface, identity))
    }

    fn klib_body_class_contract(
        &self,
        classifier: TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        self.children
            .iter()
            .find_map(|child| child.klib_body_class_contract(classifier))
    }

    fn publishes_klib_class(&self, classifier: TypeName) -> bool {
        self.children
            .iter()
            .any(|child| child.publishes_klib_class(classifier))
    }

    fn external_callable_by_dependency(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        crate::fir::ExternalCallableId,
        crate::libraries::ExternalCallableRealization,
    )> {
        self.children
            .iter()
            .find_map(|child| child.external_callable_by_dependency(identity))
    }

    fn runtime_export_roots(&self) -> Vec<crate::libraries::KlibDependencyCallable> {
        self.children
            .iter()
            .flat_map(|child| child.runtime_export_roots())
            .collect()
    }

    fn klib_overridden_callables(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Vec<crate::libraries::KlibDependencyCallable> {
        self.children
            .iter()
            .flat_map(|child| child.klib_overridden_callables(identity))
            .collect()
    }

    fn is_platform_stdlib_dependency(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> bool {
        self.children
            .iter()
            .any(|child| child.is_platform_stdlib_dependency(identity))
    }

    /// As for callables, only the child that assigned the opaque identity answers for it.
    fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        self.children
            .iter()
            .find_map(|child| child.external_property(identity))
    }

    fn classifier_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        // First source wins (user shadows library), as in `symbols`.
        self.children
            .iter()
            .map(|child| child.classifier_symbols(namespace, name))
            .find(|facet| facet.classifier_name.is_some())
            .unwrap_or_default()
    }

    fn symbols(&self, namespace: SymbolNamespace, name: &str) -> std::sync::Arc<ResolvedSymbols> {
        use crate::libraries::Callables;
        // Classifier: first source wins (user shadows library). Callables: concatenate in precedence
        // order (each overload keeps its origin) — functions XOR a property, so take whichever appears.
        // A single contributing source (the common case) passes its record through unmerged.
        let mut records: Vec<std::sync::Arc<ResolvedSymbols>> = Vec::new();
        for c in &self.children {
            let r = c.symbols(namespace, name);
            if !r.is_empty() {
                records.push(r);
            }
        }
        match records.len() {
            0 => std::sync::Arc::new(ResolvedSymbols::default()),
            1 => records.pop().expect("one record"),
            _ => {
                let mut classifier = None;
                let mut classifier_name = None;
                let mut classifier_declaration = None;
                let mut builtin_classifier = false;
                let mut fns = Vec::new();
                let mut props = Vec::new();
                let mut importable_declaration = false;
                for r in &records {
                    // Declaration identity owns classifier precedence even when its physical shape
                    // lives in another provider (for example a source function-type alias).
                    if classifier_name.is_none() {
                        classifier = r.classifier.clone();
                        classifier_name = r.classifier_name;
                        classifier_declaration = r.classifier_declaration.clone();
                        builtin_classifier = r.builtin_classifier;
                    }
                    match &r.callables {
                        Callables::Functions(f) => fns.extend(f.overloads.iter().cloned()),
                        Callables::Properties(p) => props.extend(p.overloads.iter().cloned()),
                        Callables::Both {
                            functions,
                            properties,
                        } => {
                            fns.extend(functions.overloads.iter().cloned());
                            props.extend(properties.overloads.iter().cloned());
                        }
                        Callables::None => {}
                    }
                    importable_declaration |= r.importable_declaration;
                }
                let callables = match (fns.is_empty(), props.is_empty()) {
                    (false, false) => Callables::Both {
                        functions: FunctionSet { overloads: fns },
                        properties: PropertySet { overloads: props },
                    },
                    (false, true) => Callables::Functions(FunctionSet { overloads: fns }),
                    (true, false) => Callables::Properties(PropertySet { overloads: props }),
                    (true, true) => Callables::None,
                };
                std::sync::Arc::new(ResolvedSymbols {
                    classifier_name,
                    classifier_declaration,
                    classifier,
                    builtin_classifier,
                    callables,
                    companion_extensions: Callables::concat(
                        records.iter().map(|record| &record.companion_extensions),
                    ),
                    importable_declaration,
                })
            }
        }
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.children
            .iter()
            .map(|source| source.platform_flexible_upper_bound(lower))
            .find(|upper| *upper != lower)
            .unwrap_or(lower)
    }

    fn type_variable_bounds(&self, name: &str) -> Option<Vec<Ty>> {
        self.children
            .iter()
            .find_map(|source| source.type_variable_bounds(name))
    }
}

/// Caller-owned memo for repeated reads from an immutable composite source.
///
/// A checker creates one cache for its bounded source unit and drops it with that unit. The cache
/// therefore retains only normalized declaration records, never syntax or executable bodies, and
/// cannot outlive or conceal mutation of any contributing provider.
#[derive(Default)]
pub(crate) struct SymbolQueryCache {
    declaration_names: std::cell::RefCell<
        crate::fx_hash::HashMap<
            ClassifierDeclarationKey,
            Option<Option<crate::types::ClassifierDeclarationName>>,
        >,
    >,
    /// Applied nominal parents are valid only within the declaration view this cache owns.
    nominal_supertypes: std::cell::RefCell<crate::fx_hash::HashMap<Ty, Box<[Ty]>>>,
    /// Keyed by NAME, and every miss and hit hashes that string. The default hasher is SipHash,
    /// which is a cryptographic-strength choice this cache does not need: the keys are internal
    /// declaration spellings, never attacker-supplied, and the map lives and dies inside one source
    /// unit. The compiler's FxHash map keeps this hot index deterministic and cheap to hash.
    records: std::cell::RefCell<
        crate::fx_hash::HashMap<
            SymbolNamespace,
            crate::fx_hash::HashMap<String, std::sync::Arc<ResolvedSymbols>>,
        >,
    >,
    /// The classifier half alone, for queries that never read callables.
    facets: std::cell::RefCell<
        crate::fx_hash::HashMap<
            SymbolNamespace,
            crate::fx_hash::HashMap<String, std::sync::Arc<crate::libraries::ClassifierFacet>>,
        >,
    >,
    /// The classifier declared at an identity: no namespace decomposition or string key on a hit.
    declared:
        std::cell::RefCell<crate::fx_hash::HashMap<TypeName, Option<std::sync::Arc<LibraryType>>>>,
    /// Normalized member families of the same immutable federation, read once per receiver, view
    /// and name; see [`HierarchyMemberMemo`].
    hierarchy_members: HierarchyMemberMemo,
    /// Subtype answers between ground types of the same immutable federation.
    ground_subtypes: GroundSubtypeMemo,
}

impl SymbolQueryCache {
    #[cfg(test)]
    pub(crate) fn ground_subtypes(&self) -> &GroundSubtypeMemo {
        &self.ground_subtypes
    }
}

/// Immutable composite view backed by a caller-owned [`SymbolQueryCache`].
pub(crate) struct CachedCompositeSource<'a> {
    source: CompositeSource<'a>,
    cache: &'a SymbolQueryCache,
    precise_flexible_lower: bool,
}

impl<'a> CachedCompositeSource<'a> {
    pub(crate) fn with_numeric_classes(mut self, enabled: bool) -> Self {
        self.source = self.source.with_numeric_classes(enabled);
        self
    }

    pub(crate) fn new(children: Vec<&'a dyn SymbolSource>, cache: &'a SymbolQueryCache) -> Self {
        Self::from_composite(CompositeSource::new(children), cache)
    }

    pub(crate) fn from_composite(source: CompositeSource<'a>, cache: &'a SymbolQueryCache) -> Self {
        Self {
            source,
            cache,
            precise_flexible_lower: false,
        }
    }

    pub(crate) fn with_precise_flexible_lower(mut self, enabled: bool) -> Self {
        self.precise_flexible_lower = enabled;
        self
    }
}

impl SymbolSource for CachedCompositeSource<'_> {
    fn numeric_class_actualizations(&self, internal: TypeName) -> Option<Vec<Ty>> {
        self.source.numeric_class_actualizations(internal)
    }

    fn erases_collection_argument(
        &self,
        declaration: &crate::types::OverriddenDeclaration,
    ) -> bool {
        self.source.erases_collection_argument(declaration)
    }

    fn precise_flexible_lower_constraint(&self) -> bool {
        self.precise_flexible_lower
    }

    fn hierarchy_member_memo(&self) -> Option<&HierarchyMemberMemo> {
        Some(&self.cache.hierarchy_members)
    }

    fn ground_subtype_memo(&self) -> Option<&GroundSubtypeMemo> {
        Some(&self.cache.ground_subtypes)
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        if let Some(name) = self.cache.declaration_names.borrow().get(&declaration) {
            return name.clone();
        }
        let name = self.source.classifier_declaration_name(declaration);
        self.cache
            .declaration_names
            .borrow_mut()
            .insert(declaration, name.clone());
        name
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        self.source.package_exists(parent, name)
    }

    fn api_withheld_callable(&self, owner: TypeName, name: &str) -> bool {
        self.source.api_withheld_callable(owner, name)
    }

    fn companion_protected_member_exposure(&self, member: CompanionMember<'_>) -> Option<bool> {
        self.source.companion_protected_member_exposure(member)
    }

    fn project_nominal_supertypes(&self, ty: Ty) -> Option<Vec<Ty>> {
        if let Some(applied) = self.cache.nominal_supertypes.borrow().get(&ty) {
            return Some(applied.to_vec());
        }
        let applied = self.source.project_nominal_supertypes(ty)?;
        self.cache
            .nominal_supertypes
            .borrow_mut()
            .insert(ty, applied.clone().into_boxed_slice());
        Some(applied)
    }

    fn actualized_expect(&self, internal: TypeName) -> Option<TypeName> {
        self.source.actualized_expect(internal)
    }

    fn classifier_for_hierarchy(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        self.source.classifier_for_hierarchy(internal)
    }

    fn sees_function(&self, function: &crate::libraries::FunctionInfo) -> bool {
        self.source.sees_function(function)
    }

    fn sees_property(&self, property: &crate::libraries::PropertyInfo) -> bool {
        self.source.sees_property(property)
    }

    fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        self.source.external_callable(identity)
    }

    fn republished_default_holder(
        &self,
        dispatch_interface: TypeName,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::NonvirtualCallRealization> {
        self.source
            .republished_default_holder(dispatch_interface, identity)
    }

    fn klib_body_class_contract(
        &self,
        classifier: TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        self.source.klib_body_class_contract(classifier)
    }

    fn publishes_klib_class(&self, classifier: TypeName) -> bool {
        self.source.publishes_klib_class(classifier)
    }

    fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        self.source.external_property(identity)
    }

    fn declared_classifier(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        if let Some(hit) = self.cache.declared.borrow().get(&internal) {
            return hit.clone();
        }
        let (namespace, name) = SymbolNamespace::classifier_key(internal);
        let facet = self.classifier_symbols(namespace, name);
        let declared = facet.declared_at(internal);
        self.cache
            .declared
            .borrow_mut()
            .insert(internal, declared.clone());
        declared
    }

    fn classifier_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        if let Some(facet) = self
            .cache
            .facets
            .borrow()
            .get(&namespace)
            .and_then(|facets| facets.get(name))
        {
            return facet.clone();
        }
        // A full record already composed for this key carries the same facet.
        if let Some(symbols) = self
            .cache
            .records
            .borrow()
            .get(&namespace)
            .and_then(|records| records.get(name))
        {
            return std::sync::Arc::new(symbols.classifier_facet());
        }
        let facet = self.source.classifier_symbols(namespace, name);
        self.cache
            .facets
            .borrow_mut()
            .entry(namespace)
            .or_default()
            .insert(name.to_owned(), facet.clone());
        facet
    }

    fn symbols(&self, namespace: SymbolNamespace, name: &str) -> std::sync::Arc<ResolvedSymbols> {
        if let Some(symbols) = self
            .cache
            .records
            .borrow()
            .get(&namespace)
            .and_then(|records| records.get(name))
        {
            return symbols.clone();
        }
        let symbols = self.source.symbols(namespace, name);
        self.cache
            .records
            .borrow_mut()
            .entry(namespace)
            .or_default()
            .insert(name.to_owned(), symbols.clone());
        symbols
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.source.platform_flexible_upper_bound(lower)
    }

    fn type_variable_bounds(&self, name: &str) -> Option<Vec<Ty>> {
        self.source.type_variable_bounds(name)
    }

    fn generated_serializer_singleton(&self, classifier: TypeName) -> Option<TypeName> {
        self.source.generated_serializer_singleton(classifier)
    }

    fn serializable_class_elements(
        &self,
        classifier: TypeName,
    ) -> Option<crate::types::SerializableClassElements> {
        self.source.serializable_class_elements(classifier)
    }

    fn enum_entries(&self, classifier: TypeName) -> Option<Vec<crate::types::EnumEntryFacts>> {
        self.source.enum_entries(classifier)
    }

    fn annotation_conventions(&self) -> &AnnotationConventions {
        self.source.annotation_conventions()
    }
}

/// A dependency declaration's own parameters and result, as the provider that assigned
/// `identity` normalized them, or `None` when it cannot realize `identity`.
pub(crate) fn realized_declaration_signature(
    source: &dyn SymbolSource,
    identity: crate::fir::ExternalCallableId,
) -> Option<(Box<[Ty]>, Ty)> {
    let realization = source.external_callable(identity)?;
    let callable = &realization.callable;
    let parameters = callable
        .declared_params
        .clone()
        .or_else(|| {
            callable.generic_sig.as_ref().map(|signature| {
                if realization.kind == crate::libraries::ExternalCallableKind::Extension {
                    signature.parameters_with_receiver(callable.context_count)
                } else {
                    signature.params.clone().into_boxed_slice()
                }
            })
        })
        .unwrap_or_else(|| callable.params.as_slice().into());
    let result = callable
        .declared_ret
        .or_else(|| callable.generic_sig.as_ref().map(|signature| signature.ret))
        .unwrap_or(callable.ret);
    Some((parameters, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{
        Callables, ClassifierDeclaration, FnKind, FunctionInfo, LibraryCallable, LibraryType,
        PropKind, PropertyInfo, Visibility,
    };
    use crate::types::Ty;
    use std::cell::{Cell, RefCell};

    struct CountingEmptySource {
        queries: Cell<usize>,
    }

    impl SymbolSource for CountingEmptySource {
        fn symbols(
            &self,
            _namespace: SymbolNamespace,
            _name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            self.queries.set(self.queries.get() + 1);
            std::sync::Arc::new(ResolvedSymbols::default())
        }
    }

    #[test]
    fn cached_composite_reuses_the_complete_record_without_allocating_a_hit_key() {
        let source = CountingEmptySource {
            queries: Cell::new(0),
        };
        let cache = SymbolQueryCache::default();
        let composite = CachedCompositeSource::new(vec![&source], &cache);
        let namespace = SymbolNamespace::Package(TypeName::ROOT);

        let first = composite.symbols(namespace, "missing");
        let second = composite.symbols(namespace, "missing");

        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(source.queries.get(), 1);
    }

    struct PropertyRealizationSource;

    impl SymbolSource for PropertyRealizationSource {
        fn external_property(
            &self,
            identity: crate::fir::ExternalPropertyId,
        ) -> Option<crate::libraries::ExternalPropertyRealization> {
            (identity == crate::fir::ExternalPropertyId::from_raw(7)).then(|| {
                crate::libraries::ExternalPropertyRealization {
                    name: "answer".to_owned(),
                    getter: crate::fir::ExternalCallableId::from_raw(11),
                    setter: None,
                    declares_value_class_storage: false,
                    compile_time_constant: None,
                }
            })
        }
    }

    #[test]
    fn composite_wrappers_forward_an_external_property_to_its_provider() {
        let provider = PropertyRealizationSource;
        let identity = crate::fir::ExternalPropertyId::from_raw(7);
        let direct = CompositeSource::new(vec![&provider]);
        assert_eq!(
            direct
                .external_property(identity)
                .expect("the assigning provider answers through a composite")
                .name,
            "answer"
        );

        let cache = SymbolQueryCache::default();
        let cached = CachedCompositeSource::new(vec![&provider], &cache);
        assert_eq!(
            cached
                .external_property(identity)
                .expect("the assigning provider answers through a cached composite")
                .getter,
            crate::fir::ExternalCallableId::from_raw(11)
        );
    }

    /// A minimal source: one top-level overload of a chosen name, one type shape.
    struct FakeSource {
        fn_name: Option<String>, // a top-level fn this source provides
        owner: String,           // owner stamped on its callable (proxy for "origin")
        typed: Option<String>,   // an internal name this source has a shape for
    }

    fn callable(owner: &str, name: &str) -> LibraryCallable {
        LibraryCallable::library(owner, name, vec![], Ty::Unit, Ty::Unit, "()V")
    }

    fn declared(source: &dyn SymbolSource, receiver: Ty, name: &str) -> Callables {
        crate::symbol_resolver::declared_member_callables(source, receiver, name)
    }

    impl FakeSource {
        fn classifier_record(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
            if self
                .typed
                .as_deref()
                .is_some_and(|name| internal.matches(name))
            {
                let mut declared_callables = crate::fx_hash::HashMap::default();
                if let Some(name) = &self.fn_name {
                    declared_callables.insert(
                        name.clone(),
                        Callables::from_parts(
                            FunctionSet {
                                overloads: vec![FunctionInfo::plain(
                                    FnKind::Member,
                                    None,
                                    callable(&self.owner, name),
                                )],
                            },
                            PropertySet {
                                overloads: vec![PropertyInfo {
                                    stores_backing_field: false,
                                    return_value_status: None,
                                    name: name.clone(),
                                    kind: PropKind::Member,
                                    receiver: None,
                                    associated_classifier: None,
                                    associated_access_owner: None,
                                    companion_associated: false,
                                    formals: Vec::new(),
                                    ty: Ty::Int,
                                    context_count: 0,
                                    context_param_names: Vec::new(),
                                    context_parameter_identities: Vec::new(),
                                    getter: callable(&self.owner, name),
                                    setter: None,
                                    setter_visibility: Visibility::Public,
                                    setter_parameter_name: None,
                                    is_const: false,
                                    implicit_integer_coercion: false,
                                    compile_time_constant: None,
                                    metadata_constant_read: false,
                                    deprecated_hidden: false,
                                    accessor_availability: Default::default(),
                                    is_final: false,
                                    visibility: Visibility::Public,
                                    owner: self.owner.as_str().into(),
                                    receiver_rank: 0,
                                    source_key: None,
                                    stable_declaration: None,
                                    source_visible: true,
                                    getter_declaration: None,
                                    setter_declaration: None,
                                    source_member: None,
                                    producer: crate::libraries::PropertyProducer::KotlinAccessor,
                                    read_stability:
                                        crate::libraries::PropertyReadStability::Unstable,
                                }],
                            },
                        ),
                    );
                }
                Some(std::sync::Arc::new(LibraryType {
                    klib_identity: None,
                    runtime_exception: None,
                    declaration_name: None,
                    is_kotlin: true,
                    is_data: false,
                    is_full_value: false,
                    access: crate::libraries::ClassifierAccess::Public,
                    source_file: None,
                    stable_declaration: None,
                    is_nested: false,
                    outer_instance: None,
                    kind: crate::libraries::TypeKind::Class,
                    inheritance: crate::libraries::ClassifierInheritance {
                        is_extensible: self.owner == "library",
                        ..Default::default()
                    },
                    supertypes: vec![self.owner.clone()].into(),
                    supertype_templates: vec![Ty::obj(&self.owner)],
                    constructors: vec![],
                    hidden_member_properties: Default::default(),
                    hidden_constructors: Vec::new(),
                    hidden_deprecated_callables: Default::default(),
                    declared_callables: declared_callables.into(),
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
                    enum_entries: Vec::new(),
                    enum_entries_accessor: None,
                    named_parameter_lists: Vec::new(),
                    annotations: Vec::new(),
                    retention: None,
                    annotation_targets: None,
                    mapped_collection: None,
                    mapped_builtin: false,
                    is_external: false,
                    annotation_element_defaults: Vec::new(),
                    deprecation: None,
                }))
            } else {
                None
            }
        }
    }

    impl SymbolSource for FakeSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            // The record at `(namespace, name)`: this fake's type (when `typed` matches) and its one top-level
            // overload (when `fn_name` matches).
            let classifier_name = namespace.existing_classifier(name);
            let classifier = classifier_name.and_then(|name| self.classifier_record(name));
            let callables = if namespace == SymbolNamespace::Package(TypeName::ROOT)
                && self.fn_name.as_deref() == Some(name)
            {
                crate::libraries::Callables::Functions(FunctionSet {
                    overloads: vec![FunctionInfo::plain(
                        FnKind::TopLevel,
                        None,
                        callable(&self.owner, name),
                    )],
                })
            } else {
                crate::libraries::Callables::None
            };
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: crate::libraries::Callables::None,
                classifier_declaration: classifier
                    .as_ref()
                    .and(classifier_name)
                    .map(crate::libraries::ClassifierDeclaration::Ordinary),
                classifier_name: classifier.as_ref().map(|classifier| {
                    classifier
                        .alias_target
                        .unwrap_or_else(|| classifier_name.expect("classifier identity"))
                }),
                classifier,
                builtin_classifier: false,
                callables,
                importable_declaration: false,
            })
        }
    }

    fn module() -> FakeSource {
        FakeSource {
            fn_name: Some("greet".into()),
            owner: "module".into(),
            typed: Some("shared".into()),
        }
    }

    fn library() -> FakeSource {
        FakeSource {
            fn_name: Some("greet".into()), // clashes with module on `greet`
            owner: "library".into(),
            typed: Some("shared".into()), // clashes with module on `shared`
        }
    }

    #[test]
    fn functions_concatenates_in_precedence_order() {
        let m = module();
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        let fs = declared(&c, Ty::obj("shared"), "greet").into_parts().0;
        // The classifier record follows first-source precedence.
        assert_eq!(fs.overloads.len(), 1);
        assert!(fs.overloads[0].callable.owner.matches("module"));
    }

    #[test]
    fn functions_empty_when_no_source_has_name() {
        let m = module();
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        assert!(declared(&c, Ty::obj("shared"), "absent")
            .into_parts()
            .0
            .overloads
            .is_empty());
    }

    #[test]
    fn properties_concatenate_in_precedence_order() {
        // The property query federates exactly like `functions`: both sources contribute an overload of
        // `greet`, the module's (first) coming first, each keeping its own origin.
        let m = module();
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        let ps = declared(&c, Ty::obj("shared"), "greet").into_parts().1;
        assert_eq!(ps.overloads.len(), 1);
        assert!(ps.overloads[0].owner.matches("module"));
    }

    #[test]
    fn properties_empty_when_no_source_has_name() {
        let m = module();
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        assert!(declared(&c, Ty::obj("shared"), "absent")
            .into_parts()
            .1
            .overloads
            .is_empty());
        // A receiver-scoped query also finds nothing here (the fakes only provide top-level props).
        assert!(declared(&c, Ty::obj("X"), "absent")
            .into_parts()
            .1
            .overloads
            .is_empty());
    }

    #[test]
    fn classifier_takes_the_earliest_source() {
        let m = module();
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        // Both define `shared`; the module (first) wins.
        let t = c
            .classifier(crate::types::type_name("shared"))
            .expect("a shape");
        assert_eq!(t.supertypes.to_vec(), vec!["module".to_string()]);
        assert!(!t.inheritance.is_extensible);
        assert!(
            l.classifier(crate::types::type_name("shared"))
                .expect("a library classifier")
                .inheritance
                .is_extensible
        );
    }

    #[test]
    fn classifier_comes_from_the_first_source_that_declares_it() {
        // Only the library has `lib/only`.
        let lib = FakeSource {
            fn_name: None,
            owner: "library".into(),
            typed: Some("lib/only".into()),
        };
        let m = module();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &lib]);
        assert!(c.classifier(crate::types::type_name("lib/only")).is_some());
        assert!(c.classifier(crate::types::type_name("nope")).is_none());
    }

    #[test]
    fn nested_composite_is_a_source() {
        let m = module();
        let inner = CompositeSource::new(vec![&m as &dyn SymbolSource]);
        let l = library();
        let outer = CompositeSource::new(vec![&inner as &dyn SymbolSource, &l]);
        // Nesting works: the inner composite's module overload is found, library appends after.
        let fs = declared(&outer, Ty::obj("shared"), "greet").into_parts().0;
        assert_eq!(fs.overloads.len(), 1);
        assert!(fs.overloads[0].callable.owner.matches("module"));
    }

    #[test]
    fn push_appends_at_lowest_precedence() {
        let m = module();
        let l = library();
        let mut c = CompositeSource::new(vec![&m as &dyn SymbolSource]);
        c.push(&l);
        let fs = declared(&c, Ty::obj("shared"), "greet").into_parts().0;
        assert_eq!(fs.overloads.len(), 1);
        assert!(fs.overloads[0].callable.owner.matches("module"));
    }

    #[test]
    fn empty_composite_has_no_functions_and_no_types() {
        let c = CompositeSource::default();
        assert!(declared(&c, Ty::obj("R"), "anything")
            .into_parts()
            .0
            .overloads
            .is_empty());
        assert!(c.classifier(crate::types::type_name("anything")).is_none());
    }

    #[test]
    fn symbols_passes_a_single_contributor_through() {
        // Only the library answers `greet`: the composite must surface its record intact (the
        // single-record fast path) and stay empty for an unknown name.
        let m = FakeSource {
            fn_name: None,
            owner: "module".into(),
            typed: None,
        };
        let l = library();
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        let r = c.symbols(SymbolNamespace::Package(TypeName::ROOT), "greet");
        assert!(r.classifier.is_none());
        match &r.callables {
            crate::libraries::Callables::Functions(f) => {
                assert_eq!(f.overloads.len(), 1);
                assert!(f.overloads[0].callable.owner.matches("library"));
            }
            _ => panic!("expected functions"),
        }
        assert!(c
            .symbols(SymbolNamespace::Package(TypeName::ROOT), "missing")
            .is_empty());
    }

    #[test]
    fn symbols_merges_classifier_and_callables_across_children() {
        // The module knows the TYPE `shared`, the library the FUNCTION `shared` — the merged record
        // carries both namespaces, classifier from the earliest contributor, overloads concatenated in
        // precedence order.
        let m = FakeSource {
            fn_name: Some("shared".into()),
            owner: "module".into(),
            typed: Some("shared".into()),
        };
        let l = FakeSource {
            fn_name: Some("shared".into()),
            owner: "library".into(),
            typed: Some("shared".into()),
        };
        let c = CompositeSource::new(vec![&m as &dyn SymbolSource, &l]);
        let r = c.symbols(SymbolNamespace::Package(TypeName::ROOT), "shared");
        let classifier = r
            .classifier
            .as_ref()
            .expect("merged record keeps the classifier");
        assert!(classifier.supertypes.contains("module"));
        match &r.callables {
            crate::libraries::Callables::Functions(f) => {
                assert_eq!(f.overloads.len(), 2);
                assert!(f.overloads[0].callable.owner.matches("module"));
                assert!(f.overloads[1].callable.owner.matches("library"));
            }
            _ => panic!("expected functions"),
        }
    }

    /// Publishes one classifier and counts how often it is probed.
    struct ProbedClassifierSource {
        widget: TypeName,
        queries: Cell<usize>,
    }

    impl SymbolSource for ProbedClassifierSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            self.queries.set(self.queries.get() + 1);
            if SymbolNamespace::classifier_key(self.widget) != (namespace, name) {
                return std::sync::Arc::new(ResolvedSymbols::default());
            }
            std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(self.widget),
                classifier_declaration: Some(ClassifierDeclaration::Ordinary(self.widget)),
                classifier: Some(std::sync::Arc::new(LibraryType::declaration_header())),
                ..ResolvedSymbols::default()
            })
        }
    }

    #[test]
    fn cached_composite_answers_identity_queries_from_one_provider_probe() {
        let widget = crate::types::type_name("classifier_memo/Widget");
        let source = ProbedClassifierSource {
            widget,
            queries: Cell::new(0),
        };
        let cache = SymbolQueryCache::default();
        let cached = CachedCompositeSource::new(vec![&source], &cache);
        let first = cached.classifier(widget).expect("declared classifier");
        let second = cached.classifier(widget).expect("memoized classifier");
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(source.queries.get(), 1);
        let facet =
            cached.classifier_symbols(SymbolNamespace::Package(widget.namespace()), "Widget");
        assert_eq!(facet.classifier_name, Some(widget));
        assert_eq!(
            source.queries.get(),
            1,
            "the facet of an identity query already probed is shared"
        );
        let absent = crate::types::type_name("classifier_memo/Absent");
        assert!(cached.classifier(absent).is_none());
        assert!(cached.classifier(absent).is_none());
        assert_eq!(source.queries.get(), 2);
    }

    #[test]
    fn missing_textual_symbol_probe_does_not_intern_a_type_name() {
        const MISSING: &str = "property_name_that_must_never_enter_the_type_tree_7f36a9";
        assert!(crate::types::existing_type_name(MISSING).is_none());

        let source = FakeSource {
            fn_name: None,
            owner: "empty".into(),
            typed: None,
        };
        assert!(source
            .symbols(SymbolNamespace::Package(TypeName::ROOT), MISSING)
            .is_empty());

        assert!(
            crate::types::existing_type_name(MISSING).is_none(),
            "a callable miss must remain a string and must not pollute the classifier name tree"
        );
    }

    #[test]
    fn classifier_keys_preserve_root_packages_and_immediate_classifier_owners() {
        let top = crate::types::type_name("Top");
        assert_eq!(
            SymbolNamespace::classifier_key(top),
            (SymbolNamespace::Package(TypeName::ROOT), "Top")
        );

        let nested = crate::types::type_name("sample/Outer$Inner$Deep");
        assert_eq!(
            SymbolNamespace::classifier_key(nested),
            (
                SymbolNamespace::Classifier(crate::types::type_name("sample/Outer$Inner")),
                "Deep",
            )
        );
    }

    #[test]
    fn exact_classifier_keys_preserve_complete_literal_dollar_segments() {
        let owner = crate::types::type_name("classifier_keys/ExactSegments");
        for segment in ["Ordinary", "I$N", "M$N", "$serializer"] {
            let nested = owner.nested_child(segment);
            assert_eq!(nested.exact_nested_owner(), Some(owner));
            assert_eq!(
                SymbolNamespace::classifier_key(nested),
                (SymbolNamespace::Classifier(owner), segment)
            );
        }
    }

    #[test]
    fn exact_classifier_keys_preserve_a_literal_dollar_in_the_owner() {
        let root = crate::types::type_name("classifier_keys/NestedSegments");
        let owner = root.nested_child("Holder$Literal");
        let nested = owner.nested_child("I$N");
        assert_eq!(
            SymbolNamespace::classifier_key(owner),
            (SymbolNamespace::Classifier(root), "Holder$Literal")
        );
        assert_eq!(
            SymbolNamespace::classifier_key(nested),
            (SymbolNamespace::Classifier(owner), "I$N")
        );
    }

    #[test]
    fn an_exact_classifier_owner_precedes_an_interned_textual_prefix() {
        let owner = crate::types::type_name("classifier_keys/PrefixOwner");
        let prefix = owner.nested_child("M");
        let nested = owner.nested_child("M$N");
        let other = owner.nested_child("N");
        assert_eq!(nested.exact_nested_owner(), Some(owner));
        assert_ne!(nested.exact_nested_owner(), Some(prefix));
        assert_eq!(
            SymbolNamespace::classifier_key(nested),
            (SymbolNamespace::Classifier(owner), "M$N")
        );
        assert_ne!(
            SymbolNamespace::classifier_key(nested),
            SymbolNamespace::classifier_key(other)
        );
    }

    struct DeclaredClassifierSource {
        records:
            crate::fx_hash::HashMap<(SymbolNamespace, String), std::sync::Arc<ResolvedSymbols>>,
        queries: RefCell<Vec<(SymbolNamespace, String)>>,
    }

    impl SymbolSource for DeclaredClassifierSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let key = (namespace, name.to_owned());
            self.queries.borrow_mut().push(key.clone());
            self.records.get(&key).cloned().unwrap_or_default()
        }
    }

    #[test]
    fn literal_nested_classifiers_round_trip_through_direct_and_cached_providers() {
        let owner = crate::types::type_name("classifier_keys/ProviderOwner");
        let nested = owner.nested_child("M$N");
        let other = owner.nested_child("N");
        let namespace = SymbolNamespace::Classifier(owner);
        let record = |identity| {
            std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(identity),
                classifier_declaration: Some(ClassifierDeclaration::Ordinary(identity)),
                classifier: Some(std::sync::Arc::new(LibraryType::declaration_header())),
                ..ResolvedSymbols::default()
            })
        };
        let expected = record(nested);
        let source = DeclaredClassifierSource {
            records: [
                ((namespace, "M$N".to_owned()), expected.clone()),
                ((namespace, "N".to_owned()), record(other)),
            ]
            .into_iter()
            .collect(),
            queries: RefCell::default(),
        };
        let selected = source.symbols(namespace, "M$N");
        let projected = source.classifier(nested).expect("the selected declaration");
        assert!(std::sync::Arc::ptr_eq(&selected, &expected));
        assert!(std::sync::Arc::ptr_eq(
            selected.classifier.as_ref().expect("a declared classifier"),
            &projected
        ));

        let cache = SymbolQueryCache::default();
        let cached = CachedCompositeSource::new(vec![&source], &cache);
        let selected = cached.symbols(namespace, "M$N");
        let projected = cached
            .classifier(nested)
            .expect("the same cached declaration");
        assert_eq!(selected.classifier_name, Some(nested));
        assert!(std::sync::Arc::ptr_eq(
            expected.classifier.as_ref().expect("a declared classifier"),
            &projected
        ));
        assert!(std::sync::Arc::ptr_eq(
            &selected,
            &cached.symbols(namespace, "M$N")
        ));
        let key = (namespace, "M$N".to_owned());
        assert_eq!(
            *source.queries.borrow(),
            vec![key.clone(), key.clone(), key]
        );
    }

    #[test]
    fn classifier_keys_keep_legacy_encoded_and_package_namespaces() {
        let owner = crate::types::type_name("classifier_keys_legacy/Outer");
        // A raw child preserves the legacy encoding without declaring a nested owner.
        let nested = crate::types::type_name_child(
            crate::types::type_name("classifier_keys_legacy"),
            "Outer$Inner",
        );
        assert_eq!(nested.exact_nested_owner(), None);
        assert_eq!(
            SymbolNamespace::classifier_key(nested),
            (SymbolNamespace::Classifier(owner), "Inner")
        );
        let package = crate::types::type_name("classifier_keys_legacy");
        let top = crate::types::type_name_child(package, "Top");
        assert_eq!(
            SymbolNamespace::classifier_key(top),
            (SymbolNamespace::Package(package), "Top")
        );
        let top = crate::types::type_name("ClassifierKeyDefaultRoot");
        assert_eq!(
            SymbolNamespace::classifier_key(top),
            (
                SymbolNamespace::Package(TypeName::ROOT),
                "ClassifierKeyDefaultRoot"
            )
        );
    }

    struct ProvenanceSource {
        identity: TypeName,
        builtin: bool,
    }

    impl SymbolSource for ProvenanceSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let Some(identity) = namespace
                .existing_classifier(name)
                .filter(|identity| *identity == self.identity)
            else {
                return std::sync::Arc::new(ResolvedSymbols::default());
            };
            std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(identity),
                classifier_declaration: Some(ClassifierDeclaration::Ordinary(identity)),
                classifier: Some(std::sync::Arc::new(LibraryType::declaration_header())),
                builtin_classifier: self.builtin,
                ..ResolvedSymbols::default()
            })
        }
    }

    #[test]
    fn an_earlier_classifier_keeps_its_own_builtin_provenance() {
        let list = crate::types::type_name("kotlin/collections/List");
        let package = crate::types::type_name("kotlin/collections");
        let user = ProvenanceSource {
            identity: list,
            builtin: false,
        };
        let builtin = ProvenanceSource {
            identity: list,
            builtin: true,
        };
        let earlier = CompositeSource::new(vec![&user as &dyn SymbolSource, &builtin]);
        let record = earlier.symbols(SymbolNamespace::Package(package), "List");
        assert_eq!(record.classifier_name, Some(list));
        assert!(!record.builtin_classifier);

        let named = crate::symbol_resolver::ClassifierImportLevel {
            packages: vec![package],
            builtins_only: true,
            callable_position: (crate::libraries::CallableScopeRung::Import, 2),
        };
        let star = crate::symbol_resolver::ClassifierImportLevel {
            packages: vec![package],
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::Import, 1),
        };
        assert!(
            crate::symbol_resolver::classifier_candidates_at_import_level(&earlier, "List", &named)
                .is_empty()
        );
        assert_eq!(
            crate::symbol_resolver::classifier_candidates_at_import_level(&earlier, "List", &star),
            vec![list]
        );

        let selected = CompositeSource::new(vec![&builtin as &dyn SymbolSource, &user]);
        assert!(
            selected
                .symbols(SymbolNamespace::Package(package), "List")
                .builtin_classifier
        );
        assert_eq!(
            crate::symbol_resolver::classifier_candidates_at_import_level(
                &selected, "List", &named
            ),
            vec![list]
        );
    }

    struct IdentityOnlySource {
        declaration: TypeName,
        target: TypeName,
    }

    impl SymbolSource for IdentityOnlySource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            if namespace.existing_classifier(name) != Some(self.declaration) {
                return std::sync::Arc::new(ResolvedSymbols::default());
            }
            std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(self.target),
                classifier_declaration: Some(crate::libraries::ClassifierDeclaration::Ordinary(
                    self.declaration,
                )),
                ..ResolvedSymbols::default()
            })
        }
    }

    #[test]
    fn an_identity_only_classifier_record_still_owns_composite_precedence() {
        let declaration = crate::types::type_name("sample/Alias");
        let target = crate::types::type_name("kotlin/Function1");
        let alias = IdentityOnlySource {
            declaration,
            target,
        };
        let lower = ProvenanceSource {
            identity: declaration,
            builtin: false,
        };
        let source = CompositeSource::new(vec![&alias as &dyn SymbolSource, &lower]);
        let record = source.symbols(
            SymbolNamespace::Package(crate::types::type_name("sample")),
            "Alias",
        );
        assert_eq!(record.classifier_name, Some(target));
        assert_eq!(
            record.classifier_declaration,
            Some(crate::libraries::ClassifierDeclaration::Ordinary(
                declaration
            ))
        );
        assert!(record.classifier.is_none());
    }
}
