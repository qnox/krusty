//! What one declaration, and one library object, contributes to a body walk.
//!
//! Each record is a function of the libraries and their API level alone: no root, earlier walk or
//! source file changes it. A provider whose declarations are fixed for its lifetime therefore keeps
//! the records, and every compilation over it walks a declaration's body once between them. What a
//! walk has already reached, and whatever depends on it, stays in the walk.

use std::sync::{Arc, RwLock};

use super::{sam_facts, type_facts, CheckedKlibBodyError};
use crate::backend::target_calls::TargetAddedConstructors;
use crate::fir::ExternalCallableId;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{CheckedKlibSamDeclaration, CheckedMemberCallEdge, KlibSamKey};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::klib_lowering::InheritedDefault;
use crate::libraries::KlibDependencyCallable;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

/// The records one provider keeps.
#[derive(Default)]
pub(super) struct WalkMemo {
    pub(super) declarations: Records<KlibDependencyCallable, WalkedDeclaration>,
    objects: Records<TypeName, WalkedObject>,
}

#[cfg(test)]
impl WalkMemo {
    pub(super) fn len(&self) -> (usize, usize) {
        (
            self.declarations.0.read().expect("unpoisoned").len(),
            self.objects.0.read().expect("unpoisoned").len(),
        )
    }
}

pub(super) struct Records<K, V>(RwLock<HashMap<K, Arc<V>>>);

impl<K, V> Default for Records<K, V> {
    fn default() -> Self {
        Self(RwLock::default())
    }
}

impl<K: Clone + Eq + std::hash::Hash, V> Records<K, V> {
    pub(super) fn get(&self, key: &K) -> Option<Arc<V>> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// Keep `record` for `key`. When two compilations derive one at once, both get the first.
    pub(super) fn keep(&self, key: K, record: V) -> Arc<V> {
        self.0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(key)
            .or_insert_with(|| Arc::new(record))
            .clone()
    }
}

/// One declaration's contribution, in the order the walk applies it.
#[derive(Default)]
pub(super) struct WalkedDeclaration {
    pub(super) classifier_roots: Vec<TypeName>,
    pub(super) sam_declarations: Vec<(KlibSamKey, CheckedKlibSamDeclaration)>,
    /// What the body calls and overrides.
    pub(super) callees: Vec<KlibDependencyCallable>,
    pub(super) inherited_defaults: Vec<InheritedDefault>,
    /// The objects the body reads as values.
    pub(super) objects: Vec<TypeName>,
    /// What initializing a constructed class and expanding the call reach.
    pub(super) initializer_callees: Vec<KlibDependencyCallable>,
    /// The members the declaration is or reaches (a function type's `invoke` its overrides draw an
    /// edge to), with their builtin implementations before a target's represented classes
    /// complete them.
    pub(super) members: Vec<(ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>)>,
    pub(super) semantic_types: Vec<Ty>,
    /// The classes whose instances reaching the declaration reads.
    pub(super) instance_objects: Vec<TypeName>,
    /// What the declaring class and its instances reach.
    pub(super) instance_callees: Vec<KlibDependencyCallable>,
    pub(super) constructor: bool,
    pub(super) member_edge: Option<CheckedMemberCallEdge>,
}

/// The constructors the target's rewrite builds for a reached call that no serialized body names
/// (the call is `KType.arguments` where the target builds the stdlib's projection list). The
/// target's own declaration of what it adds decides, so the frozen edges and the emitted roots
/// cannot disagree. It depends on the target, so it is not part of the kept record.
pub(super) fn target_added_constructors(
    source: &dyn SymbolSource,
    added: Option<TargetAddedConstructors>,
    identity: &KlibDependencyCallable,
) -> Vec<KlibDependencyCallable> {
    let Some(added) = added else {
        return Vec::new();
    };
    let rewrites = source
        .external_callable_by_dependency(identity)
        .is_some_and(|(_, realization)| (added.rewrites)(&realization));
    if !rewrites {
        return Vec::new();
    }
    let projection_list = crate::resolve::ktype_selection::selected_projection_list(source);
    (added.constructors)(projection_list.as_ref())
        .into_iter()
        .filter_map(|constructor| source.external_callable(constructor))
        .filter_map(|constructor| constructor.dependency_callable)
        .collect()
}

pub(super) fn walk(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    entries_factory: Option<&KlibDependencyCallable>,
    identity: &KlibDependencyCallable,
) -> Result<WalkedDeclaration, CheckedKlibBodyError> {
    let mut walked = WalkedDeclaration::default();
    // A `lateinit` property's `isInitialized` is lowered to a null check of its field: its own
    // body is never called, so the walk reaches nothing through it.
    if source
        .external_callable_by_dependency(identity)
        .is_some_and(|(_, realization)| {
            realization
                .klib_body_callable()
                .is_some_and(crate::klib_lowering::is_lateinit_initialization)
        })
    {
        return Ok(walked);
    }
    // The references of the body's tree are bound now, so lowering only looks them up.
    source.bind_klib_body_references(identity);
    let emitted = crate::klib_lowering::emitted_body(bodies, identity)
        .map_err(|reason| CheckedKlibBodyError::Body(Box::new((identity.clone(), reason))))?;
    // A member that overrides the `invoke` of a function type draws an edge to the language's
    // declaration, whose builtin implementations the unit carries: the walked function's own, and
    // those of the local classes the body materializes.
    let overridden = bodies
        .function(identity)
        .into_iter()
        .flat_map(|(_, function)| function.overridden.iter())
        .chain(&emitted.local_class_overridden);
    let invokes = crate::klib_lowering::function_type_invoke_targets(
        source,
        bodies,
        &identity.module,
        overridden,
    )
    .map_err(|reason| CheckedKlibBodyError::Body(Box::new((identity.clone(), reason))))?;
    for invoke in invokes {
        let implementations =
            crate::resolve::builtin_implementation::for_external_member(source, invoke)?;
        walked.members.push((invoke, implementations));
    }
    walked
        .classifier_roots
        .extend(bodies.type_classifiers_in_body(identity).iter().copied());
    walked
        .classifier_roots
        .extend(emitted.hierarchy_roots.iter().copied());
    for (signature, name) in emitted.sam_classifiers.iter().cloned() {
        let key = (identity.module.clone(), signature.clone());
        if let Some(declaration) =
            sam_facts::freeze(source, bodies, &identity.module, &signature, name)
        {
            walked.sam_declarations.push((key, declaration));
        }
    }
    walked.callees.extend(bodies.direct_callees(identity));
    walked.callees.extend(bodies.overridden_callables(identity));
    walked.callees.extend(emitted.callables.iter().cloned());
    // A local class the body materializes carries the interface defaults it inherits once a
    // walked body calls a declaration one implements, as the emission closure releases them.
    walked.inherited_defaults.extend(
        emitted
            .inherited_defaults
            .iter()
            .cloned()
            .map(|(body, implemented)| InheritedDefault { body, implemented }),
    );
    // An object the body reads as a value is materialized with its initialization and the
    // members dispatch reaches, as the emission closure walks it.
    walked.objects.extend(
        emitted
            .objects
            .iter()
            .filter_map(crate::klib_lowering::object_classifier),
    );
    // A reached constructor's initialization is serialized on its owning class. These are
    // declaration facts only: common class initialization still selects executable roots.
    walked.initializer_callees.extend(
        bodies
            .constructor_initializer_callables(identity, crate::klib_lowering::EMITTED_CALL_FORMS),
    );

    // A constructor of a class private to its library is the unit's, whether or not the provider
    // publishes the class, as the emission closure walks it.
    let provider = source.external_callable_by_dependency(identity);
    let Some((external, realization)) = provider.filter(|_| {
        !(bodies.is_library_private(identity) && bodies.is_lowered_by_the_unit(identity, true))
    }) else {
        // A constructor of a class private to its library has no provider declaration: its
        // delegation to a public superclass constructor is the one edge to that declaration,
        // which the class's initialization walks read from.
        walked
            .initializer_callees
            .extend(crate::klib_lowering::delegated_constructor_chain(
                bodies, identity,
            ));
        // A member of such a class is lowered with the class's constructors.
        walked
            .initializer_callees
            .extend(crate::klib_lowering::declaring_class_constructors(
                bodies, identity,
            ));
        // And the class's members are emitted whole with it.
        walked
            .initializer_callees
            .extend(crate::klib_lowering::declaring_class_members(
                bodies, identity,
            ));
        return Ok(walked);
    };
    if realization.dependency_callable.as_ref() != Some(identity) {
        return Err(external.into());
    }
    // Every reached member is dispatched by the lowered body, including one with no body of its
    // own (`Iterator.next`, `Any.equals`). Its builtin implementations are a fact of the
    // declaration, under the same property-or-function name the source handoff uses.
    if realization.kind == crate::libraries::ExternalCallableKind::Member {
        let implementations =
            crate::resolve::builtin_implementation::for_external_member(source, external)?;
        walked.members.push((external, implementations));
    }
    let Some(selected) = realization.klib_body_callable() else {
        return Ok(walked);
    };
    // A continuation interception's call expands to its coroutine class's own interception.
    match crate::klib_lowering::expansion_member(selected, bodies) {
        Ok(member) => walked.initializer_callees.extend(member),
        Err(_) => return Err(external.into()),
    }
    // A counted loop over a collection's or text's indices reads the receiver's size.
    match crate::klib_lowering::indices_bound_member(selected, bodies) {
        Ok(member) => walked.initializer_callees.extend(member),
        Err(_) => return Err(external.into()),
    }
    walked
        .semantic_types
        .extend(selected.params().iter().copied());
    walked.semantic_types.push(selected.ret());
    walked
        .semantic_types
        .extend(selected.type_parameters().iter().copied());
    // Reaching an ordinary object member or an implicit enum accessor also reads the declared
    // instances, even when the body has no explicit instance read.
    let member_instance_owner = selected
        .class_contract()
        .filter(|class| {
            selected.kind() == crate::libraries::ExternalCallableKind::Member
                && class.declares_instances()
                && class.emits_members()
        })
        .map(|class| class.classifier);
    walked.instance_objects.extend(
        member_instance_owner.into_iter().chain(
            selected
                .implicit_enum_instance_class(source)
                .map(|class| class.classifier),
        ),
    );
    // Emission lowers a member of an ordinary class with the class the constructors that
    // initialize it materialize, and closes their initialization with the member: the members
    // dispatch reaches on the class included.
    if let Some(class) = selected.class_contract().filter(|class| {
        !class.is_value && selected.kind() == crate::libraries::ExternalCallableKind::Member
    }) {
        walked.instance_callees.extend(
            crate::klib_lowering::initializing_constructors(class, bodies).unwrap_or_default(),
        );
    }
    // Emission closes a constructor through the same initialization plan: superclass arguments,
    // field and block initializers, dispatched members, and a materialized superclass
    // constructor. Initializer-root symbols omit the members dispatch reaches, so an override
    // emitted with the class can call `kotlin.Any.toString` without the checker ever freezing
    // that edge.
    // An enum the walk reaches is materialized with its synthetic `entries` body, whose checked
    // edge is the selected factory whatever the target makes of the class.
    walked.instance_callees.extend(
        selected
            .class_contract()
            .and_then(|class| synthetic_entries_edge(bodies, class, entries_factory)),
    );
    walked.constructor = realization.kind == crate::libraries::ExternalCallableKind::Constructor;
    if walked.constructor {
        plan_initialization(
            source,
            bodies,
            entries_factory,
            identity,
            selected,
            &mut walked,
        );
    }
    // A boxed value class's instances dispatch to its overrides, which emission walks with a
    // construction or a member of the class. An unsigned array's are frozen for every target:
    // only a target that dispatches its boxes to them walks them.
    if matches!(
        realization.kind,
        crate::libraries::ExternalCallableKind::Constructor
            | crate::libraries::ExternalCallableKind::Member
    ) && selected
        .class_contract()
        .is_some_and(|class| class.has_unit_box() || class.is_array_value_class())
    {
        // A class whose overrides do not authenticate is declined by emission with its own
        // reason; there are no override edges to freeze for it.
        if let Ok(overrides) = crate::klib_lowering::value_class_overrides(selected, bodies) {
            walked
                .instance_callees
                .extend(overrides.into_iter().map(|value| value.identity));
        }
    }
    if realization.kind != crate::libraries::ExternalCallableKind::Member {
        return Ok(walked);
    }
    // Every instance a member of a materialized ordinary class is called on was created by that
    // class's primary constructor, so emission materializes the class with the member and closes
    // its initialization and dispatched members. The walk reaches them the same way.
    if let Some(class) = selected.class_contract().filter(|class| {
        !class.is_value && class.kind != crate::libraries::TypeKind::Enum && class.emits_members()
    }) {
        if let Some(primary) = class.primary_constructor.clone() {
            walked.instance_callees.push(KlibDependencyCallable {
                module: class.module.clone(),
                declaration: crate::libraries::KlibDeclarationSignature::Public(primary),
            });
        }
    }
    let Some(crate::types::SemanticCallableOwner::Classifier(owner)) = selected.declaration_owner()
    else {
        return Err(external.into());
    };
    if realization.callable.external_identity != Some(external)
        || realization.declaration_owner
            != Some(crate::types::SemanticCallableOwner::Classifier(owner))
    {
        return Err(external.into());
    }
    if !matches!(
        &identity.declaration,
        crate::libraries::KlibDeclarationSignature::Accessor(_)
    ) {
        // A member of a hidden class (private to its class, or nested in a private one), and a
        // member private to its class, is published to no hierarchy, so no lookup through its
        // owner finds it; its realization is the declaration.
        walked.member_edge = Some(
            if selected.class_contract().is_some_and(|class| class.hidden)
                || realization.callable.visibility == crate::types::Visibility::Private
            {
                CheckedMemberCallEdge {
                    semantic_role: realization.callable.semantic_role,
                    overridden: realization.callable.overridden_declarations.clone(),
                }
            } else {
                klib_dependency_member_call_edge(source, owner, selected.name(), external)?
            },
        );
    }
    Ok(walked)
}

/// What running the constructor `identity` initializes its class reaches. The plan is checked
/// against the hierarchy of the classes its own delegation chain names.
fn plan_initialization(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    entries_factory: Option<&KlibDependencyCallable>,
    identity: &KlibDependencyCallable,
    selected: crate::libraries::KlibBodyCallable<'_>,
    walked: &mut WalkedDeclaration,
) {
    let chain = superclass_realizations(source, bodies, identity);
    let declarations = std::iter::once(selected)
        .chain(
            chain
                .iter()
                .filter_map(|super_| super_.klib_body_callable()),
        )
        .collect::<Vec<_>>();
    let mut classifiers = Vec::new();
    let mut types = Vec::new();
    for declaration in &declarations {
        classifiers.extend(declaration.class_contract().map(|class| class.classifier));
        classifiers.extend(
            bodies
                .type_classifiers_in_body(declaration.identity())
                .iter()
                .copied(),
        );
        types.extend(declaration.params().iter().copied());
        types.push(declaration.ret());
        types.extend(declaration.type_parameters().iter().copied());
    }
    let hierarchy = type_facts::freeze(source, classifiers, std::iter::empty(), types);
    let facts = with_chain(
        crate::klib_lowering::KlibCalleeFacts::new([selected])
            .with_enum_entries_factory(entries_factory.cloned())
            .with_type_oracle(&hierarchy)
            .with_unadmitted_superclass_as_target_boundary(),
        &chain,
    );
    // A plan that does not admit the class contributes nothing. Emission declines that
    // constructor on its own; this walk must not turn that decline into a missing member-edge
    // failure.
    let Ok(initialization) = facts.constructor_initialization(identity, bodies) else {
        return;
    };
    walked
        .instance_callees
        .extend(initialization.callees().ok().flatten().unwrap_or_default());
    // A declared object or enum read by a constructor initializer is materialized even when no
    // ordinary function body contains that read.
    walked.instance_objects.extend(
        initialization
            .objects()
            .unwrap_or_default()
            .iter()
            .filter_map(crate::klib_lowering::object_classifier),
    );
    // Emission emits each member dispatch reaches with the class, though no walked body calls it.
    walked
        .instance_callees
        .extend(initialization.dispatched_members().unwrap_or_default());
    // The interface defaults the class inherits wait, as an object's do, for a walked body to
    // call a declaration one implements, as emission holds them.
    walked
        .inherited_defaults
        .extend(initialization.inherited_defaults().unwrap_or_default());
}

/// What reading one library object, or boxed unsigned array, as a value reaches.
#[derive(Default)]
struct WalkedObject {
    callees: Vec<KlibDependencyCallable>,
    inherited_defaults: Vec<InheritedDefault>,
    objects: Vec<TypeName>,
}

/// The object reads of one walk, each class once.
pub(super) struct ObjectReader<'w> {
    pub(super) source: &'w dyn SymbolSource,
    pub(super) bodies: &'w KlibDeclarationBodies,
    pub(super) entries_factory: Option<&'w KlibDependencyCallable>,
    pub(super) memo: Option<&'w WalkMemo>,
    pub(super) seen: &'w mut HashSet<TypeName>,
}

impl ObjectReader<'_> {
    /// Declarations the emission closure reaches through the library objects `objects` names: each
    /// admitted object's initialization, with the members dispatch reaches, and those of the
    /// objects that initialization reads in turn. An object no unit admits contributes nothing.
    pub(super) fn read(
        &mut self,
        objects: impl IntoIterator<Item = TypeName>,
        defaults: &mut Vec<InheritedDefault>,
    ) -> Result<Vec<KlibDependencyCallable>, ExternalCallableId> {
        let mut callees = Vec::new();
        let mut pending = objects.into_iter().collect::<Vec<_>>();
        while let Some(object) = pending.pop() {
            if !self.seen.insert(object) {
                continue;
            }
            let walked = match self.memo.and_then(|memo| memo.objects.get(&object)) {
                Some(walked) => walked,
                None => {
                    let walked = self.walk(object)?;
                    match self.memo {
                        Some(memo) => memo.objects.keep(object, walked),
                        None => Arc::new(walked),
                    }
                }
            };
            callees.extend_from_slice(&walked.callees);
            defaults.extend_from_slice(&walked.inherited_defaults);
            pending.extend_from_slice(&walked.objects);
        }
        Ok(callees)
    }

    fn walk(&self, object: TypeName) -> Result<WalkedObject, ExternalCallableId> {
        let Self {
            source,
            bodies,
            entries_factory,
            ..
        } = *self;
        let mut walked = WalkedObject::default();
        let Some(class) = source.klib_body_class_contract(object) else {
            return Ok(walked);
        };
        if class.is_array_value_class() {
            // An unsigned array the source holds dispatches to its class's overrides.
            walked.callees = array_class_override_callees(source, bodies, &class)?;
            return Ok(walked);
        }
        if !(class.declares_instances() && class.emits_members()) {
            return Ok(walked);
        }
        walked
            .callees
            .extend(synthetic_entries_edge(bodies, &class, entries_factory));
        let Some(primary) = class.primary_constructor.clone() else {
            return Ok(walked);
        };
        let constructor = KlibDependencyCallable {
            module: class.module.clone(),
            declaration: crate::libraries::KlibDeclarationSignature::Public(primary),
        };
        let chain = superclass_realizations(source, bodies, &constructor);
        let hierarchy = type_facts::freeze(
            source,
            [class.classifier].into_iter().chain(
                bodies
                    .type_classifiers_in_body(&constructor)
                    .iter()
                    .copied(),
            ),
            std::iter::empty(),
            [Ty::obj_name(class.classifier)],
        );
        let facts = with_chain(
            crate::klib_lowering::KlibCalleeFacts::new([])
                .with_enum_entries_factory(entries_factory.cloned())
                .with_type_oracle(&hierarchy),
            &chain,
        );
        if let Ok(Some(initialization)) = facts.declared_instances_callees(&class, bodies) {
            walked.callees.extend(initialization);
        }
        // The emitted dispatch table may reach an inherited class body that no initializer
        // calls and that the class does not declare. Freeze the same edges emission walks.
        walked.callees.extend(
            facts
                .declared_instances_dispatched_members(&class, bodies)
                .unwrap_or_default(),
        );
        // The interface defaults the object inherits wait for a walked body to call a declaration
        // they implement, as emission releases them.
        walked.inherited_defaults.extend(
            facts
                .object_inherited_defaults(&class, bodies)
                .unwrap_or_default(),
        );
        walked.objects.extend(
            facts
                .declared_instances_objects(&class, bodies)
                .unwrap_or_default()
                .iter()
                .filter_map(crate::klib_lowering::object_classifier),
        );
        Ok(walked)
    }
}

/// The overrides of the unsigned array class `class` its instances dispatch to, selected through
/// its primary constructor: the class has no construction or member of the source's own to
/// select them by.
fn array_class_override_callees(
    source: &dyn SymbolSource,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    class: &crate::libraries::KlibBodyClassContract,
) -> Result<Vec<crate::libraries::KlibDependencyCallable>, ExternalCallableId> {
    let Some(constructor) = class.primary_constructor_dependency() else {
        return Ok(Vec::new());
    };
    let Some((external, realization)) = source.external_callable_by_dependency(&constructor) else {
        return Ok(Vec::new());
    };
    let Some(selected) = realization.klib_body_callable() else {
        return Ok(Vec::new());
    };
    crate::klib_lowering::value_class_overrides(selected, bodies)
        .map(|overrides| overrides.into_iter().map(|value| value.identity).collect())
        .map_err(|_| external)
}

/// The selected `enumEntries` factory as the checked edge of `class`'s synthetic `entries` body,
/// when `class` is an enum that declares one.
fn synthetic_entries_edge(
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    class: &crate::libraries::KlibBodyClassContract,
    entries_factory: Option<&crate::libraries::KlibDependencyCallable>,
) -> Option<crate::libraries::KlibDependencyCallable> {
    entries_factory
        .filter(|_| {
            class.kind == crate::libraries::TypeKind::Enum
                && bodies.declares_synthetic_enum_entries(&class.module, &class.signature)
        })
        .cloned()
}

/// The realizations of the superclass constructors `constructor` delegates to, which the
/// emission closure admits an initialization with.
fn superclass_realizations(
    source: &dyn SymbolSource,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    constructor: &crate::libraries::KlibDependencyCallable,
) -> Vec<crate::libraries::ExternalCallableRealization> {
    let mut chain = Vec::new();
    let mut constructor = constructor.clone();
    let mut seen = crate::fx_hash::HashSet::default();
    while let Some(superclass) =
        crate::klib_lowering::delegated_superclass_constructor(bodies, &constructor)
    {
        if !seen.insert(superclass.clone()) {
            break;
        }
        let Some((_, realization)) = source.external_callable_by_dependency(&superclass) else {
            break;
        };
        chain.push(realization);
        constructor = superclass;
    }
    chain
}

/// `facts` with the declarations `chain` realizes.
fn with_chain<'a>(
    mut facts: crate::klib_lowering::KlibCalleeFacts<'a>,
    chain: &'a [crate::libraries::ExternalCallableRealization],
) -> crate::klib_lowering::KlibCalleeFacts<'a> {
    for realization in chain {
        if let Some(callable) = realization.klib_body_callable() {
            facts = facts.with_declaration(callable);
        }
    }
    facts
}

/// Resolve the exact declaration in its common member hierarchy and freeze the edge facts that
/// KLIB dependency-body lowering needs. The body symbol already selected `identity`; this only
/// checks that provider identity against the common hierarchy and records its checked semantics.
pub(crate) fn klib_dependency_member_call_edge(
    source: &dyn SymbolSource,
    owner: TypeName,
    name: &str,
    identity: ExternalCallableId,
) -> Result<CheckedMemberCallEdge, ExternalCallableId> {
    let callables =
        crate::symbol_resolver::member_declarations_in_hierarchy(source, Ty::obj_name(owner), name);
    let mut found = callables
        .functions()
        .iter()
        .filter(|function| function.callable.external_identity == Some(identity));
    let (Some(function), None) = (found.next(), found.next()) else {
        return Err(identity);
    };
    Ok(CheckedMemberCallEdge {
        semantic_role: function.callable.semantic_role,
        overridden: function.callable.overridden_declarations.clone(),
    })
}
