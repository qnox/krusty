//! The provider records of the dependency declarations a checked call selected, by exact KLIB
//! identity.
//!
//! The body library's producer graph resolves a serialized call to an exact module-qualified
//! identity before this table is consulted. When a checked source call also selected that identity,
//! its provider record (normalized parameters, result and parameter identities, exactly as the
//! backend handoff froze them) must agree with the serialized header. A bare signature is never a
//! key and an unrelated source selection is never an origin fallback.

use std::rc::Rc;

use crate::fx_hash::{HashMap, HashSet};

use crate::libraries::{KlibBodyCallable, KlibDependencyCallable};

/// The admitted superclasses already planned for these facts, by superclass constructor.
///
/// Admission reads the facts it is memoized in, so a copy that adds declarations starts empty.
#[derive(Default)]
struct SuperclassAdmissions(
    std::cell::RefCell<
        HashMap<
            KlibDependencyCallable,
            Result<
                Option<super::class_initialization::AdmittedSuperclass>,
                super::decline::KlibBodyDeclineReason,
            >,
        >,
    >,
);

impl Clone for SuperclassAdmissions {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// What one class contributes to emission, by classifier, derived once per class.
///
/// Whether a class is materialized is a fact about the class, read by each of its members, so the
/// derivation reads only the frozen facts: [`KlibCalleeFacts::frozen`], without the declarations a
/// caller layered for one member. Which member asks first then never decides the answer, and every
/// copy that layers declarations over the frozen facts shares the memo. It is filled only once
/// emission has begun, when the frozen facts are complete.
pub(crate) struct ClassMemo<T>(Rc<std::cell::RefCell<HashMap<crate::types::TypeName, T>>>);

impl<T> Clone for ClassMemo<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for ClassMemo<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<T: Clone> ClassMemo<T> {
    pub(crate) fn get_or_derive<'a>(
        &self,
        classifier: crate::types::TypeName,
        facts: &KlibCalleeFacts<'a>,
        derive: impl FnOnce(&KlibCalleeFacts<'a>) -> T,
    ) -> T {
        if let Some(derived) = self.0.borrow().get(&classifier) {
            return derived.clone();
        }
        let derived = derive(&facts.frozen());
        self.0.borrow_mut().insert(classifier, derived.clone());
        derived
    }
}

/// The exact edges an object's admitted initialization executes, and the library objects it
/// reads as values.
#[derive(Clone)]
pub(crate) struct DeclaredInstancesInitialization {
    pub(crate) callees: Vec<KlibDependencyCallable>,
    pub(crate) objects: Vec<crate::metadata::id_signature::KlibPublicIdSignature>,
}

pub(crate) type ClassMaterializations = ClassMemo<Result<Vec<KlibDependencyCallable>, String>>;
pub(crate) type ObjectInitializations =
    ClassMemo<Result<Option<DeclaredInstancesInitialization>, String>>;

/// Frozen dependency declarations by their exact module-qualified KLIB identity.
#[derive(Clone, Default)]
pub struct KlibCalleeFacts<'a> {
    callables: Rc<HashMap<&'a KlibDependencyCallable, IndexedKlibCallee<'a>>>,
    /// The declarations recorded over `callables` since the table was frozen. A copy that adds a
    /// declaration or two layers them here and shares the frozen table instead of cloning it.
    layer: HashMap<&'a KlibDependencyCallable, IndexedKlibCallee<'a>>,
    /// The identities of the frozen table by their declaration signature: the producers of one
    /// declaration across modules, read without walking the table.
    producers:
        Rc<HashMap<crate::libraries::KlibDeclarationSignature, Vec<&'a KlibDependencyCallable>>>,
    superclass_admissions: SuperclassAdmissions,
    class_materializations: ClassMaterializations,
    object_initializations: ObjectInitializations,
    /// Builtin dispatch facts derived for each exact member identity before common-IR lowering.
    builtin_implementation_facts:
        Rc<HashMap<crate::fir::ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>>>,
    /// Header evidence is not a checked source call which requires an executable export.
    selected: Rc<HashSet<&'a KlibDependencyCallable>>,
    /// Same-compilation declaration identities for reference equality. These do not grant an
    /// executable external export or turn header evidence into a checked source selection.
    reference_targets: Rc<HashMap<&'a KlibDependencyCallable, crate::fir::ExternalCallableId>>,
    /// Explicit same-compilation hierarchy evidence for authenticated dependency types.
    class_type_oracle: Option<&'a dyn crate::assignable::TypeOracle>,
    /// The classifiers whose representation the target owns, and so their singleton values too.
    target_classifiers: Option<&'a dyn Fn(crate::types::TypeName) -> bool>,
    /// Whether a superclass no unit could materialize is read as the boundary a target that
    /// represents it keeps, for a walk that has no target to ask.
    unadmitted_superclass_is_target_boundary: bool,
    /// The members of those classifiers the target does not answer, which the library's own body
    /// supplies.
    target_left_members:
        Option<&'a dyn Fn(crate::libraries::DependencyCallableSignature<'_>) -> bool>,
    /// The checked call edge facts of reachable dependency members, by declaration.
    ///
    /// This and the other frozen graph facts are filled once, before lowering derives per-body
    /// copies of the table with extra declarations, so the copies share them.
    member_edges: Rc<HashMap<KlibDependencyCallable, CallEdge>>,
    js_externals: Rc<HashMap<KlibDependencyCallable, super::js_externals::JsExternalDeclaration>>,
    sam_declarations: Rc<HashMap<crate::ir::KlibSamKey, crate::ir::CheckedKlibSamDeclaration>>,
    /// The getter that bounds a counted loop over the indices of a collection or text, by the
    /// `indices` getter the closure reached. Resolved once, with the closure.
    indices_bounds: Rc<HashMap<KlibDependencyCallable, KlibDependencyCallable>>,
    /// The library objects and enum classes whose instances the closed bodies read, by classifier.
    read_classes: Rc<HashMap<crate::types::TypeName, crate::libraries::KlibBodyClassContract>>,
    /// The classes declaring a private member a class nested in them calls, by classifier.
    private_member_classes:
        Rc<HashMap<crate::types::TypeName, crate::libraries::KlibBodyClassContract>>,
    /// The checked edge of an enum's synthetic `entries` body: the selected `enumEntries`.
    enum_entries_factory: Option<KlibDependencyCallable>,
    /// The prepared-inline copies of the loaded libraries' inline functions, which a call of a
    /// suspend inline function expands from.
    expansion_copies: Option<&'a crate::klib_libraries::KlibDeclarationBodies>,
    /// The interface defaults a materialized object or local class declares and emits.
    object_defaults: Rc<HashSet<KlibDependencyCallable>>,
}

#[derive(Clone)]
enum IndexedKlibCallee<'a> {
    Selected(Vec<KlibBodyCallable<'a>>),
    /// Two frozen declarations claim the signature. Each identity names one declaration, so the
    /// table answers for neither rather than picking one.
    Ambiguous,
}

/// What one exact identity contributes to a lowering operation.
#[derive(Clone, Copy)]
pub(super) enum KlibCalleeFact<'facts, 'callable> {
    /// One declaration selected through one or more exact call-edge singleton variants.
    Selected(&'facts [KlibBodyCallable<'callable>]),
    Ambiguous,
}

/// Shared name retained for the checked member-call edge consumed by KLIB body lowering.
pub(crate) type CallEdge = crate::ir::CheckedMemberCallEdge;

impl<'a> KlibCalleeFacts<'a> {
    pub(crate) fn with_js_externals(
        mut self,
        declarations: HashMap<KlibDependencyCallable, super::js_externals::JsExternalDeclaration>,
    ) -> Self {
        self.js_externals = Rc::new(declarations);
        self
    }

    pub(crate) fn js_external(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&super::js_externals::JsExternalDeclaration> {
        self.js_externals.get(identity)
    }

    /// Copy checker-produced semantic facts for the selected KLIB dependency graph.
    pub(crate) fn with_checked_dependency_facts(
        mut self,
        checked: &'a crate::ir::CheckedKlibDependencyFacts,
    ) -> Self {
        Rc::make_mut(&mut self.builtin_implementation_facts).extend(
            checked
                .builtin_implementations()
                .iter()
                .map(|(&id, facts)| (id, facts.clone())),
        );
        Rc::make_mut(&mut self.member_edges).extend(
            checked
                .member_edges()
                .iter()
                .map(|(id, edge)| (id.clone(), edge.clone())),
        );
        Rc::make_mut(&mut self.sam_declarations).extend(
            checked
                .sam_declarations()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        if let Some(hierarchy) = checked.type_hierarchy() {
            self.class_type_oracle = Some(hierarchy);
        }
        self
    }

    /// Record edges the closure authorized for members the checker has no function edge for.
    /// A checker edge is the hierarchy proof and is left as stored.
    pub(crate) fn with_authorized_member_edges(
        mut self,
        edges: impl IntoIterator<Item = (KlibDependencyCallable, CallEdge)>,
    ) -> Self {
        let member_edges = Rc::make_mut(&mut self.member_edges);
        for (identity, edge) in edges {
            member_edges.entry(identity).or_insert(edge);
        }
        self
    }

    /// Record the bounding getter the closure resolved for each `indices` getter it reached.
    pub(crate) fn with_indices_bounds(
        mut self,
        bounds: impl IntoIterator<Item = (KlibDependencyCallable, KlibDependencyCallable)>,
    ) -> Self {
        Rc::make_mut(&mut self.indices_bounds).extend(bounds);
        self
    }

    /// The getter that bounds a counted loop over the indices `getter` is.
    pub(super) fn indices_bound(
        &self,
        getter: &KlibDependencyCallable,
    ) -> Option<&KlibDependencyCallable> {
        self.indices_bounds.get(getter)
    }

    /// These facts with `factory`, the selected `enumEntries`: the checker freezing its edge, or a
    /// target that builds an enum's `entries` by calling it.
    pub(crate) fn with_enum_entries_factory(
        mut self,
        factory: Option<KlibDependencyCallable>,
    ) -> Self {
        self.enum_entries_factory = factory;
        self
    }

    /// The declaration an enum's synthetic `entries` body calls with the enum's `values()`.
    pub(super) fn enum_entries_factory(&self) -> Option<&KlibDependencyCallable> {
        self.enum_entries_factory.as_ref()
    }

    pub(super) fn sam_declaration(
        &self,
        module: &str,
        signature: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> Option<&crate::ir::CheckedKlibSamDeclaration> {
        self.sam_declarations
            .get(&(module.to_owned(), signature.clone()))
    }

    pub(crate) fn builtin_implementation_facts(
        &self,
    ) -> &HashMap<crate::fir::ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>> {
        &self.builtin_implementation_facts
    }

    /// Record the library objects and enum classes whose instances the closed bodies read.
    pub(crate) fn with_read_classes(
        mut self,
        objects: Vec<crate::libraries::KlibBodyClassContract>,
    ) -> Self {
        self.read_classes = Rc::new(
            objects
                .into_iter()
                .map(|object| (object.classifier, object))
                .collect(),
        );
        self
    }

    /// Record the classes declaring a private member a class nested in them calls.
    pub(crate) fn with_private_member_classes(
        mut self,
        classes: Vec<crate::libraries::KlibBodyClassContract>,
    ) -> Self {
        self.private_member_classes = Rc::new(
            classes
                .into_iter()
                .map(|class| (class.classifier, class))
                .collect(),
        );
        self
    }

    /// The class `classifier`, when a class nested in it calls a private member it declares.
    pub(crate) fn private_member_class(
        &self,
        classifier: crate::types::TypeName,
    ) -> Option<&crate::libraries::KlibBodyClassContract> {
        self.private_member_classes.get(&classifier)
    }

    pub(crate) fn with_object_defaults(
        mut self,
        defaults: impl IntoIterator<Item = KlibDependencyCallable>,
    ) -> Self {
        self.object_defaults = Rc::new(defaults.into_iter().collect());
        self
    }

    /// Whether the closure released `identity`, an interface default an object or a local class
    /// inherits.
    pub(crate) fn is_object_default(&self, identity: &KlibDependencyCallable) -> bool {
        self.object_defaults.contains(identity)
    }

    /// The object or enum class `classifier`, when the closed bodies read an instance of it.
    pub(crate) fn read_class(
        &self,
        classifier: crate::types::TypeName,
    ) -> Option<&crate::libraries::KlibBodyClassContract> {
        self.read_classes.get(&classifier)
    }

    /// The library objects and enum classes the closed bodies read, which the unit materializes.
    pub(crate) fn read_classes(
        &self,
    ) -> impl Iterator<Item = &crate::libraries::KlibBodyClassContract> {
        self.read_classes.values()
    }

    pub(crate) fn member_edge(&self, identity: &KlibDependencyCallable) -> Option<&CallEdge> {
        self.member_edges.get(identity)
    }

    pub(crate) fn with_reference_declarations(
        selected: impl IntoIterator<Item = KlibBodyCallable<'a>>,
        declarations: impl IntoIterator<Item = (crate::fir::ExternalCallableId, KlibBodyCallable<'a>)>,
    ) -> Self {
        let mut facts = Self::new(selected);
        for (target, declaration) in declarations {
            facts.record(declaration, false);
            if Rc::make_mut(&mut facts.reference_targets)
                .insert(declaration.identity(), target)
                .is_some_and(|previous| previous != target)
            {
                facts
                    .layer
                    .insert(declaration.identity(), IndexedKlibCallee::Ambiguous);
            }
        }
        facts.freeze()
    }

    /// The same-compilation declaration `identity` names, when the unit's closure froze one.
    pub(super) fn reference_target(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<crate::fir::ExternalCallableId> {
        self.reference_targets.get(identity).copied()
    }

    pub(super) fn reference_declaration(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<
        (
            crate::fir::ExternalCallableId,
            crate::libraries::KlibBodyCallable<'a>,
        ),
        super::decline::KlibBodyDeclineReason,
    > {
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => self
                .reference_targets
                .get(identity)
                .copied()
                .map(|target| (target, callables[0]))
                .ok_or(super::decline::KlibBodyDeclineReason::UnsupportedOperation(
                    "a callable reference without an exact provider declaration",
                )),
            _ => Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                "a callable reference has no unique provider declaration".to_owned(),
            )),
        }
    }

    /// The class hierarchy the checker froze for the selected bodies, when it froze one.
    pub(super) fn class_type_oracle(&self) -> Option<&'a dyn crate::assignable::TypeOracle> {
        self.class_type_oracle
    }

    pub(crate) fn with_type_oracle(
        mut self,
        oracle: &'a dyn crate::assignable::TypeOracle,
    ) -> Self {
        self.class_type_oracle = Some(oracle);
        self
    }

    /// Read a superclass whose initialization no unit admits as a class a target lays out itself,
    /// for a walk that runs before any target is chosen: it plans the class as each target that
    /// represents that superclass does, and a target that cannot admit it declines it on its own.
    pub(crate) fn with_unadmitted_superclass_as_target_boundary(mut self) -> Self {
        self.unadmitted_superclass_is_target_boundary = true;
        self
    }

    pub(super) fn unadmitted_superclass_is_target_boundary(&self) -> bool {
        self.unadmitted_superclass_is_target_boundary
    }

    pub(crate) fn with_target_left_members(
        mut self,
        left: &'a dyn Fn(crate::libraries::DependencyCallableSignature<'_>) -> bool,
    ) -> Self {
        self.target_left_members = Some(left);
        self
    }

    pub(crate) fn with_target_classifiers(
        mut self,
        represents: &'a dyn Fn(crate::types::TypeName) -> bool,
    ) -> Self {
        self.target_classifiers = Some(represents);
        self
    }

    /// Expand a call of a suspend inline function from its prepared copy in `copies`.
    pub(crate) fn with_expansion_copies(
        mut self,
        copies: &'a crate::klib_libraries::KlibDeclarationBodies,
    ) -> Self {
        self.expansion_copies = Some(copies);
        self
    }

    /// The prepared copy of `declaration`, the ordinary serialized `identity`, that a call of it
    /// expands from: kotlinc links a call of a suspend inline function by inlining the copy its
    /// library prepared, whose suspension intrinsics are already lowered to the continuation
    /// operations. `None` for any other declaration.
    pub(super) fn expansion_copy(
        &self,
        identity: &KlibDependencyCallable,
        declaration: &crate::metadata::klib_ir::tree::KlibIrFunction,
    ) -> Option<(
        &'a crate::metadata::klib_ir::tree::KlibIrArena,
        &'a crate::metadata::klib_ir::tree::KlibIrFunction,
    )> {
        use crate::metadata::function_flags::{IS_INLINE, IS_SUSPEND};
        let flags = declaration.base.flags;
        if flags & IS_INLINE == 0 || flags & IS_SUSPEND == 0 {
            return None;
        }
        self.expansion_copies?.function(identity)
    }

    /// Whether the target owns the representation of `classifier`, which a body then reads as the
    /// target's own value rather than through a class this unit materializes.
    pub(super) fn target_represents(&self, classifier: crate::types::TypeName) -> bool {
        self.target_classifiers
            .is_some_and(|represents| represents(classifier))
    }

    pub(super) fn constructor_bound(
        &self,
        parameters: &super::klib_types::KlibTypeParameters,
        argument: crate::types::Ty,
        bound: crate::types::Ty,
    ) -> bool {
        super::type_evidence::satisfies(self.class_type_oracle, parameters, argument, bound)
    }

    pub(super) fn same_type(&self, left: crate::types::Ty, right: crate::types::Ty) -> bool {
        super::type_evidence::same_type(self.class_type_oracle, left, right)
    }

    /// Apply a receiver to the declaring classifier through the calling compilation's explicit
    /// class evidence. Without that evidence, only the receiver's own classifier is known.
    pub(super) fn applied_supertype(
        &self,
        receiver: crate::types::Ty,
        owner: crate::types::TypeName,
    ) -> Option<crate::types::Ty> {
        match self.class_type_oracle {
            Some(classes) => crate::assignable::applied_supertype(
                classes,
                receiver,
                crate::types::Ty::obj_name(owner),
            ),
            None => (receiver.kotlin_class_internal() == Some(owner)).then_some(receiver),
        }
    }

    pub(super) fn constructor(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Option<super::constructor_calls::ConstructorDeclaration>,
        super::decline::KlibBodyDeclineReason,
    > {
        self.selected_constructor(identity)?
            .map(|selected| super::constructor_calls::authenticate(selected, bodies))
            .transpose()
    }

    fn selected_constructor(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<KlibBodyCallable<'a>>, super::decline::KlibBodyDeclineReason> {
        match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a constructor declaration".into(),
                ))
            }
            Some(KlibCalleeFact::Selected(callables))
                if callables[0].kind() == crate::libraries::ExternalCallableKind::Constructor =>
            {
                Ok(Some(callables[0]))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn authenticates_constructor(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        self.constructor(identity, bodies)
            .map(|constructor| constructor.is_some())
    }

    /// An actual emitted initializer remains a declaration edge when its producer has no raw IR.
    /// Ambiguous provider buckets and every known malformed serialized header still decline.
    pub(crate) fn authenticates_retained_constructor(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        self.selected_constructor(identity)?
            .map(|selected| super::constructor_calls::authenticate_retained(selected, bodies))
            .transpose()
            .map(|constructor| constructor.is_some())
    }

    /// The initializer graph of the same positive ordinary-class capability used by lowering.
    pub(crate) fn constructor_initialization_callees(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Option<Vec<KlibDependencyCallable>>, super::decline::KlibBodyDeclineReason> {
        self.constructor_initialization(identity, bodies)?.callees()
    }

    /// The edges of the statements every caller of the constructor `identity` of a class the
    /// target lays out runs after its delegation within the class.
    pub(crate) fn target_class_constructor_callees(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Option<Vec<KlibDependencyCallable>>, super::decline::KlibBodyDeclineReason> {
        super::class_initialization::target_class_delegation_callees(
            self.initialized_class_member(identity)?,
            bodies,
            self,
        )
    }

    /// Declines, as the body unit's linker does, when a local class delegates to the constructor
    /// `identity` of a class the target lays out whose callers run its own statements.
    pub(crate) fn check_superclass_delegation(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<(), super::decline::KlibBodyDeclineReason> {
        let Some(selected) = self.selected_constructor(identity)? else {
            return Ok(());
        };
        let represents = |classifier| self.target_represents(classifier);
        super::class_initialization::linked_constructor_expansion(
            selected,
            bodies,
            super::class_initialization::ConstructorExpansionTarget::dependency_unit(&represents),
            super::body_lowering::ConstructorRole::Delegation,
        )
        .map(|_| ())
    }

    /// The library objects the initialization of the class `identity` constructs reads as values.
    pub(crate) fn constructor_initialization_objects(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Vec<crate::metadata::id_signature::KlibPublicIdSignature>,
        super::decline::KlibBodyDeclineReason,
    > {
        self.constructor_initialization(identity, bodies)?.objects()
    }

    /// The admitted superclass the constructor `identity` initializes, planned once per fact table
    /// however many subclasses delegate to it.
    pub(super) fn admitted_superclass(
        &self,
        identity: &KlibDependencyCallable,
        plan: impl FnOnce() -> Result<
            Option<super::class_initialization::AdmittedSuperclass>,
            super::decline::KlibBodyDeclineReason,
        >,
    ) -> Result<
        Option<super::class_initialization::AdmittedSuperclass>,
        super::decline::KlibBodyDeclineReason,
    > {
        if let Some(admitted) = self.superclass_admissions.0.borrow().get(identity) {
            return admitted.clone();
        }
        let admitted = plan();
        self.superclass_admissions
            .0
            .borrow_mut()
            .insert(identity.clone(), admitted.clone());
        admitted
    }

    /// The class initialization the constructor `identity` selects, planned once for every fact a
    /// caller reads of it.
    pub(crate) fn constructor_initialization<'s, 'b>(
        &'s self,
        identity: &KlibDependencyCallable,
        bodies: &'b crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        super::class_initialization::ConstructorInitialization<'a, 'b, 's, 'a>,
        super::decline::KlibBodyDeclineReason,
    > {
        Ok(super::class_initialization::ConstructorInitialization::new(
            self.initialized_class_member(identity)?,
            bodies,
            self,
        ))
    }

    fn initialized_class_member(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<KlibBodyCallable<'a>, super::decline::KlibBodyDeclineReason> {
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => Ok(callables[0]),
            _ => Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                "an initializer has no unique selected constructor declaration".to_owned(),
            )),
        }
    }

    /// The initializer graph of `class`, an object or an enum class, when its initialization is
    /// admitted.
    pub(crate) fn declared_instances_callees(
        &self,
        class: &crate::libraries::KlibBodyClassContract,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Option<Vec<KlibDependencyCallable>>, super::decline::KlibBodyDeclineReason> {
        super::class_initialization::declared_instances_callees(class, bodies, self)
    }

    /// The library objects and enum classes the initialization of `class`, an object or an enum
    /// class, reads as values.
    pub(crate) fn declared_instances_objects(
        &self,
        class: &crate::libraries::KlibBodyClassContract,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Vec<crate::metadata::id_signature::KlibPublicIdSignature>,
        super::decline::KlibBodyDeclineReason,
    > {
        super::class_initialization::declared_instances_objects(class, bodies, self)
    }

    /// The members dispatch reaches of the object or enum class `class`.
    pub(crate) fn declared_instances_dispatched_members(
        &self,
        class: &crate::libraries::KlibBodyClassContract,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Vec<KlibDependencyCallable>, super::decline::KlibBodyDeclineReason> {
        super::class_initialization::declared_instances_dispatched_members(class, bodies, self)
    }

    /// The interface defaults the object `class` inherits, with what each implements.
    pub(crate) fn object_inherited_defaults(
        &self,
        class: &crate::libraries::KlibBodyClassContract,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Vec<super::class_initialization::InheritedDefault>,
        super::decline::KlibBodyDeclineReason,
    > {
        super::class_initialization::object_inherited_defaults(class, bodies, self)
    }

    /// The declarations the overrides of the object or enum class `class` override.
    pub(crate) fn declared_instances_overridden_declarations(
        &self,
        class: &crate::libraries::KlibBodyClassContract,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Vec<KlibDependencyCallable>, super::decline::KlibBodyDeclineReason> {
        super::class_initialization::declared_instances_overridden_declarations(class, bodies, self)
    }

    /// Check graph-owned declarations even when the root operation emits no callee body/export.
    pub(super) fn validate_root_constructor(
        &self,
        module: &str,
        signature: &crate::metadata::id_signature::KlibPublicIdSignature,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<(), super::decline::KlibBodyDeclineReason> {
        use super::decline::KlibBodyDeclineReason;
        use crate::klib_libraries::KlibCalleeOrigin;
        use crate::libraries::KlibDeclarationSignature;
        let mismatch = |detail: &str| KlibBodyDeclineReason::SignatureMismatch(detail.to_owned());
        let declaration = KlibDeclarationSignature::Public(signature.clone());
        let exact = match bodies.linked_origin(module, &declaration) {
            KlibCalleeOrigin::Ambiguous => {
                return Err(mismatch("ambiguous root constructor producer"))
            }
            KlibCalleeOrigin::Exact(identity) => Some(identity),
            KlibCalleeOrigin::Missing => None,
        };
        let reachable = bodies.body_provider_modules(module);
        let mut known = self
            .producers_of(&declaration)
            .filter(|identity| {
                reachable.contains(&identity.module)
                    && exact.as_ref().is_none_or(|exact| *identity == exact)
            })
            .collect::<Vec<_>>();
        if exact.is_none() && known.iter().any(|identity| identity.module == module) {
            known.retain(|identity| identity.module == module);
        }
        if known.len() > 1 {
            return Err(mismatch("ambiguous frozen root constructor producer"));
        }
        for identity in known {
            let Some(KlibCalleeFact::Selected(callables)) = self.get(identity) else {
                return Err(mismatch(
                    "conflicting provider contracts for the root constructor",
                ));
            };
            super::constructor_calls::authenticate_root_declaration(callables[0])?;
            if exact.is_some() {
                super::constructor_calls::authenticate(callables[0], bodies)?;
            }
        }
        if let Some(identity) = exact {
            super::constructor_calls::authenticate_root_header(&identity, bodies)?;
        }
        Ok(())
    }

    /// Authenticate a declaration the target implements without lowering its serialized body.
    pub(crate) fn target_intrinsic(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
        supports: &dyn Fn(crate::libraries::CompilerIntrinsic) -> bool,
    ) -> Result<Option<crate::libraries::CompilerIntrinsic>, super::decline::KlibBodyDeclineReason>
    {
        use super::decline::KlibBodyDeclineReason;
        use super::function_lowering::{selected_function_header, HeaderPurpose};
        let selected = match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a target declaration".to_owned(),
                ));
            }
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(None),
        };
        let Some(operation) = selected
            .compiler_intrinsic()
            .filter(|operation| supports(*operation))
        else {
            return Ok(None);
        };
        let (arena, declaration) = bodies
            .function(identity)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        // A body-bearing target leaf still authenticates its complete declared header, not the
        // narrower set of declarations whose executable bodies common lowering supports.
        selected_function_header(
            selected,
            HeaderPurpose::External,
            arena,
            declaration,
            Some(bodies),
        )?;
        Ok(Some(operation))
    }

    /// Authenticate a declaration the target recognizes by its exact declared signature and
    /// implements without lowering its serialized body.
    pub(crate) fn target_callable(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
        supports: &dyn Fn(crate::libraries::DependencyCallableSignature<'_>) -> bool,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        use super::decline::KlibBodyDeclineReason;
        use super::function_lowering::{selected_function_header, HeaderPurpose};
        let selected = match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a target declaration".to_owned(),
                ));
            }
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(false),
        };
        if !selected.declared_signature().is_some_and(supports) {
            return Ok(false);
        }
        let (arena, declaration) = bodies
            .function(identity)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        selected_function_header(
            selected,
            HeaderPurpose::External,
            arena,
            declaration,
            Some(bodies),
        )?;
        Ok(true)
    }

    /// These facts without the declarations layered over the frozen table.
    pub(crate) fn frozen(&self) -> Self {
        Self {
            layer: HashMap::default(),
            ..self.clone()
        }
    }

    pub(crate) fn class_materializations(&self) -> &ClassMaterializations {
        &self.class_materializations
    }

    pub(crate) fn object_initializations(&self) -> &ObjectInitializations {
        &self.object_initializations
    }

    pub(crate) fn with_declaration(&self, declaration: KlibBodyCallable<'a>) -> Self {
        let mut facts = self.clone();
        facts.add_declaration(declaration);
        facts
    }

    /// Record `declaration` in these facts, as [`Self::with_declaration`] does in a copy.
    pub(crate) fn add_declaration(&mut self, declaration: KlibBodyCallable<'a>) {
        self.record(declaration, false);
    }

    pub(crate) fn target_getter(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
        supports: &dyn Fn(crate::libraries::DependencyGetterSignature<'_>) -> bool,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        let selected = match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a getter declaration".to_owned(),
                ));
            }
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(false),
        };
        if !super::accessor_calls::signature(selected).is_some_and(supports) {
            return Ok(false);
        }
        super::accessor_calls::authenticate(selected, bodies).map(|getter| getter.is_some())
    }

    /// Whether `candidate` is a member the target leaves to the library's body.
    pub(crate) fn leaves_member(&self, candidate: crate::libraries::KlibBodyCallable<'_>) -> bool {
        candidate
            .declared_signature()
            .is_some_and(|signature| self.target_left_members.is_some_and(|left| left(signature)))
    }

    /// Whether `identity` is a member of a classifier whose representation the target owns that the
    /// target does not answer, so the library's own body runs as a function of the receiver.
    pub(crate) fn left_member(
        &self,
        identity: &KlibDependencyCallable,
        represents: &dyn Fn(crate::types::TypeName) -> bool,
    ) -> bool {
        let Some(KlibCalleeFact::Selected(callables)) = self.get(identity) else {
            return false;
        };
        let selected = callables[0];
        selected.is_member()
            && matches!(
                selected.declaration_owner(),
                Some(crate::types::SemanticCallableOwner::Classifier(owner)) if represents(owner)
            )
            && selected.declared_signature().is_some_and(|signature| {
                self.target_left_members.is_some_and(|left| left(signature))
            })
    }

    /// Whether `identity` is a member of a classifier whose representation the target owns.
    pub(crate) fn target_member(
        &self,
        identity: &KlibDependencyCallable,
        represents: &dyn Fn(crate::types::TypeName) -> bool,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        let selected = match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a member declaration".to_owned(),
                ));
            }
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(false),
        };
        Ok(selected.is_member()
            && matches!(
                selected.declaration_owner(),
                Some(crate::types::SemanticCallableOwner::Classifier(owner)) if represents(owner)
            )
            && !selected.declared_signature().is_some_and(|signature| {
                self.target_left_members.is_some_and(|left| left(signature))
            }))
    }

    pub(crate) fn common_primitive(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Option<super::primitive_calls::CommonPrimitiveCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        // A target that does not lay out the range class builds it by calling the declaration,
        // as a source range construction on that target does.
        Ok(self.primitive(identity, bodies)?.filter(|primitive| {
            !matches!(
                primitive.operation,
                super::primitive_calls::CommonPrimitive::RangeConstruction(_)
            ) || primitive
                .ret
                .kotlin_class_internal()
                .is_some_and(|class| self.target_represents(class))
        }))
    }

    /// The range operator `identity` is, on a target that does not lay out the range class: body
    /// lowering calls the declaration to build the range, and records the call as the range
    /// construction it is, as checked FIR lowers a source `start..end` on that target.
    pub(crate) fn called_range_construction(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<Option<crate::fir::FirRangeOperation>, super::decline::KlibBodyDeclineReason> {
        Ok(self
            .primitive(identity, bodies)?
            .and_then(|primitive| match primitive.operation {
                super::primitive_calls::CommonPrimitive::RangeConstruction(operation)
                    if !primitive
                        .ret
                        .kotlin_class_internal()
                        .is_some_and(|class| self.target_represents(class)) =>
                {
                    Some(operation)
                }
                _ => None,
            }))
    }

    /// The continuation intrinsic `identity` is, which body lowering realizes as the suspension
    /// point it stands for: no declaration of it is emitted or called.
    pub(crate) fn continuation_intrinsic(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<
        Option<super::continuation_intrinsics::ContinuationIntrinsicCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        // Two selected declarations prove no intrinsic; the call's own linking reports them.
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => {
                super::continuation_intrinsics::authenticate(callables[0])
            }
            Some(KlibCalleeFact::Ambiguous) | None => Ok(None),
        }
    }

    /// Whether `identity` is the `coroutineContext` intrinsic, which body lowering realizes as a
    /// read of the context of the body's own continuation: no declaration of it is emitted.
    pub(crate) fn coroutine_context(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<bool, super::decline::KlibBodyDeclineReason> {
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => {
                super::continuation_intrinsics::is_coroutine_context(callables[0])
            }
            Some(KlibCalleeFact::Ambiguous) | None => Ok(false),
        }
    }

    /// The enum reflection operation `identity` is, which body lowering realizes as the common
    /// operation on its type argument.
    pub(crate) fn enum_reflection(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<
        Option<super::enum_reflection::EnumReflectionCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => {
                super::enum_reflection::authenticate(callables[0])
            }
            Some(KlibCalleeFact::Ambiguous) | None => Ok(None),
        }
    }

    /// The `suspendCoroutineUninterceptedOrReturn` call shape `identity` is, authenticated against
    /// its serialized declaration; `None` for any other declaration.
    pub(super) fn unintercepted_suspension(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Option<super::body_lowering::UninterceptedSuspensionCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        // Two selected declarations prove no intrinsic; the call's own linking reports them.
        let Some(KlibCalleeFact::Selected(callables)) = self.get(identity) else {
            return Ok(None);
        };
        let selected = callables[0];
        if super::continuation_intrinsics::unintercepted_suspension(selected).is_none() {
            return Ok(None);
        }
        let (arena, declaration) = bodies
            .function(identity)
            .ok_or(super::decline::KlibBodyDeclineReason::Unjoined)?;
        super::continuation_intrinsics::authenticate_unintercepted_suspension(
            selected,
            arena,
            declaration,
        )
    }

    /// Whether `identity` is the `isInitialized` getter of `KProperty0<*>`, which body lowering
    /// expands to a null check of the designated `lateinit` field.
    pub(crate) fn lateinit_initialization(&self, identity: &KlibDependencyCallable) -> bool {
        // Two selected declarations prove nothing; the call's own linking reports them.
        matches!(self.get(identity), Some(KlibCalleeFact::Selected(callables))
            if super::lateinit_initialization::authenticate(callables[0]))
    }

    /// The continuation interception `identity` is, which body lowering expands to the coroutine
    /// class's own interception: no declaration of it is emitted or called.
    pub(crate) fn intercepted_continuation(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<
        Option<super::intercepted_continuation::InterceptedContinuationCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        // Two selected declarations prove no intrinsic; the call's own linking reports them.
        match self.get(identity) {
            Some(KlibCalleeFact::Selected(callables)) => {
                super::intercepted_continuation::authenticate(callables[0])
            }
            Some(KlibCalleeFact::Ambiguous) | None => Ok(None),
        }
    }

    fn primitive(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
    ) -> Result<
        Option<super::primitive_calls::CommonPrimitiveCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a primitive declaration".to_owned(),
                ))
            }
            Some(KlibCalleeFact::Selected(callables)) if !self.is_selected(identity) => {
                super::primitive_calls::authenticate(callables[0], bodies)
            }
            _ => Ok(None),
        }
    }

    /// Authenticate the two target-owned builtin property reads whose serialized accessor is
    /// deliberately left outside the dependency-body unit. This keeps an exact `Array.size` or
    /// `String.length` target edge as its ordinary checked property read; other target intrinsics
    /// remain external calls and are not folded into common IR.
    pub(crate) fn target_property_read(
        &self,
        identity: &KlibDependencyCallable,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
        operation: crate::libraries::CompilerIntrinsic,
    ) -> Result<
        Option<super::primitive_calls::CommonPrimitiveCall>,
        super::decline::KlibBodyDeclineReason,
    > {
        use crate::libraries::CompilerIntrinsic::{ArraySize, StringLength};
        if !matches!(operation, ArraySize | StringLength) {
            return Ok(None);
        }
        let selected = match self.get(identity) {
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(super::decline::KlibBodyDeclineReason::SignatureMismatch(
                    "conflicting provider contracts for a target property getter".to_owned(),
                ));
            }
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(None),
        };
        if selected.compiler_intrinsic() != Some(operation) {
            return Ok(None);
        }
        let Some(primitive) = super::primitive_calls::authenticate(selected, bodies)? else {
            return Ok(None);
        };
        if !matches!(
            primitive.operation,
            super::primitive_calls::CommonPrimitive::PropertyRead(found) if found == operation
        ) {
            return Ok(None);
        }
        Ok(Some(primitive))
    }

    /// Index the frozen views of a caller's selected dependency declarations.
    pub fn new(callables: impl IntoIterator<Item = KlibBodyCallable<'a>>) -> Self {
        let mut facts = Self::default();
        for callable in callables {
            Rc::make_mut(&mut facts.selected).insert(callable.identity());
            facts.record(callable, true);
        }
        facts.freeze()
    }

    /// Move the layered declarations into the shared table, so copies of these facts share them.
    fn freeze(mut self) -> Self {
        let layer = std::mem::take(&mut self.layer);
        let callables = Rc::make_mut(&mut self.callables);
        let producers = Rc::make_mut(&mut self.producers);
        for (identity, fact) in layer {
            if callables.insert(identity, fact).is_none() {
                producers
                    .entry(identity.declaration.clone())
                    .or_default()
                    .push(identity);
            }
        }
        self
    }

    /// Add exact provider header contracts without inventing source-call/export obligations.
    #[cfg(test)]
    pub(crate) fn with_declarations(
        selected: impl IntoIterator<Item = KlibBodyCallable<'a>>,
        declarations: impl IntoIterator<Item = KlibBodyCallable<'a>>,
    ) -> Self {
        let mut facts = Self::new(selected);
        for declaration in declarations {
            facts.record(declaration, false);
        }
        facts.freeze()
    }

    /// The identities of the table that declare `declaration`, a layered one once.
    fn producers_of<'s>(
        &'s self,
        declaration: &'s crate::libraries::KlibDeclarationSignature,
    ) -> impl Iterator<Item = &'a KlibDependencyCallable> + 's {
        let frozen = self
            .producers
            .get(declaration)
            .into_iter()
            .flatten()
            .copied()
            .filter(|identity| !self.layer.contains_key(*identity));
        let layered = self
            .layer
            .keys()
            .copied()
            .filter(move |identity| identity.declaration == *declaration);
        frozen.chain(layered)
    }

    pub(super) fn is_selected(&self, identity: &KlibDependencyCallable) -> bool {
        self.selected.contains(identity)
    }

    fn record(&mut self, callable: KlibBodyCallable<'a>, call_edge: bool) {
        let identity = callable.identity();
        let current = match self.layer.get(identity) {
            Some(fact) => Some(fact.clone()),
            None => self.callables.get(identity).cloned(),
        };
        let fact = match current {
            Some(IndexedKlibCallee::Selected(mut selected))
                if selected[0].same_declaration_contract(callable) =>
            {
                if call_edge
                    && !selected.iter().any(|selected| {
                        selected.singleton_dispatch() == callable.singleton_dispatch()
                    })
                {
                    selected.push(callable);
                }
                IndexedKlibCallee::Selected(selected)
            }
            Some(_) => IndexedKlibCallee::Ambiguous,
            None => IndexedKlibCallee::Selected(vec![callable]),
        };
        self.layer.insert(identity, fact);
    }

    pub(super) fn get<'facts>(
        &'facts self,
        identity: &KlibDependencyCallable,
    ) -> Option<KlibCalleeFact<'facts, 'a>> {
        match self
            .layer
            .get(identity)
            .or_else(|| self.callables.get(identity))?
        {
            IndexedKlibCallee::Selected(selected) => {
                Some(KlibCalleeFact::Selected(selected.as_slice()))
            }
            IndexedKlibCallee::Ambiguous => Some(KlibCalleeFact::Ambiguous),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{
        ExternalCallableKind, KlibBodyCallable, KlibBodyCallableShape, KlibDeclarationSignature,
    };
    use crate::types::{Ty, Visibility};

    fn identity(slot: u32) -> KlibDependencyCallable {
        KlibDependencyCallable {
            module: "m".to_string(),
            declaration: KlibDeclarationSignature::FileLocal { file: 0, slot },
        }
    }

    fn callable<'a>(name: &'a str, identity: &'a KlibDependencyCallable) -> KlibBodyCallable<'a> {
        KlibBodyCallable::new(
            KlibBodyCallableShape {
                name,
                kind: ExternalCallableKind::TopLevel,
                visibility: Visibility::Public,
                semantic_role: None,
                params: &[],
                ret: Ty::Int,
                parameter_identities: &[],
                context_count: 0,
                vararg_index: None,
                compiled_parameters: None,
                parameter_defaults: None,
                generic_signature: None,
                type_parameters: &[],
                reified_type_parameter_ordinals: &[],
                inline_modifiers: &[],
                compiler_intrinsic: None,
                range_construction: None,
                declaration_modifiers: None,
                class_contract: None,
                accessor: None,
                contract: None,
            },
            None,
            None,
            None,
            Some(identity),
        )
        .expect("a callable with an identity")
    }

    fn is_selected(facts: &KlibCalleeFacts<'_>, identity: &KlibDependencyCallable) -> bool {
        matches!(facts.get(identity), Some(KlibCalleeFact::Selected(_)))
    }

    #[test]
    fn a_copy_layers_a_declaration_without_copying_the_frozen_table() {
        let (first, second) = (identity(1), identity(2));
        let facts = KlibCalleeFacts::new([callable("first", &first)]);
        let copy = facts.with_declaration(callable("second", &second));

        assert!(Rc::ptr_eq(&facts.callables, &copy.callables));
        assert!(is_selected(&copy, &first));
        assert!(is_selected(&copy, &second));
        assert!(facts.get(&second).is_none(), "the original is unchanged");
        assert!(is_selected(&facts, &first));
        assert!(facts.is_selected(&first) && !copy.is_selected(&second));
    }

    #[test]
    fn a_layered_declaration_conflicting_with_a_frozen_one_is_ambiguous_only_in_the_copy() {
        let first = identity(1);
        let facts = KlibCalleeFacts::new([callable("first", &first)]);
        let copy = facts.with_declaration(callable("other", &first));

        assert!(matches!(copy.get(&first), Some(KlibCalleeFact::Ambiguous)));
        assert!(is_selected(&facts, &first));
    }

    fn producers<'a>(
        facts: &KlibCalleeFacts<'a>,
        of: &KlibDependencyCallable,
    ) -> Vec<&'a KlibDependencyCallable> {
        facts.producers_of(&of.declaration).collect()
    }

    #[test]
    fn a_re_added_declaration_is_one_producer_of_its_declaration() {
        let (first, second) = (identity(1), identity(2));
        let declaration = callable("first", &first);
        let facts = KlibCalleeFacts::new([declaration]);
        assert_eq!(producers(&facts, &first), vec![&first]);
        let copy = facts.with_declaration(declaration);
        assert_eq!(producers(&copy, &first), vec![&first]);
        assert!(producers(&copy, &second).is_empty());
        let both = copy.with_declaration(callable("second", &second));
        assert_eq!(producers(&both, &second), vec![&second]);
        assert_eq!(producers(&both, &first), vec![&first]);
    }

    #[test]
    fn a_class_memo_derives_from_the_frozen_facts_whichever_copy_asks_first() {
        let (first, second, third) = (identity(1), identity(2), identity(3));
        let facts = KlibCalleeFacts::new([callable("first", &first)]);
        let with_first_member = facts.with_declaration(callable("second", &second));
        let with_other_member = facts.with_declaration(callable("third", &third));
        let classifier = crate::types::type_name("p/C");
        let sees_second = |view: &KlibCalleeFacts<'_>| {
            Ok(vec![view.get(&second).is_some().to_string()]
                .into_iter()
                .map(|_| first.clone())
                .collect::<Vec<_>>())
        };
        let early = with_first_member.class_materializations().get_or_derive(
            classifier,
            &with_first_member,
            sees_second,
        );
        let late = with_other_member.class_materializations().get_or_derive(
            classifier,
            &with_other_member,
            |_| Err("rederived".to_owned()),
        );
        assert_eq!(early, late, "the memo is shared and derived once");
        let probe = std::cell::Cell::new(None);
        let other = crate::types::type_name("p/D");
        let _ = with_first_member.class_materializations().get_or_derive(
            other,
            &with_first_member,
            |view| {
                probe.set(Some(view.get(&second).is_some()));
                Ok(Vec::new())
            },
        );
        assert_eq!(
            probe.get(),
            Some(false),
            "a layered declaration is not read"
        );
    }

    #[test]
    fn re_adding_the_same_declaration_keeps_it_selected() {
        let first = identity(1);
        let declaration = callable("first", &first);
        let copy = KlibCalleeFacts::new([declaration]).with_declaration(declaration);

        assert!(is_selected(&copy, &first));
    }
}
