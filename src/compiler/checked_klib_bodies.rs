//! Checked member-call facts for declarations selected by serialized KLIB bodies.

mod sam_facts;
mod type_facts;

use crate::fir::ExternalCallableId;
use crate::ir::{CheckedKlibDependencyFacts, CheckedMemberCallEdge};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

/// A malformed emitted body keeps the precise producer declaration and reason; a member
/// whose checked facts cannot be joined keeps its existing external identity diagnostic.
#[derive(Debug)]
pub(crate) enum CheckedKlibBodyError {
    Member(ExternalCallableId),
    Body(Box<(crate::libraries::KlibDependencyCallable, &'static str)>),
}

impl From<ExternalCallableId> for CheckedKlibBodyError {
    fn from(identity: ExternalCallableId) -> Self {
        Self::Member(identity)
    }
}

impl std::fmt::Display for CheckedKlibBodyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Member(identity) => write!(
                formatter,
                "checked KLIB body graph has no exact member facts for {identity:?}"
            ),
            Self::Body(error) => write!(formatter, "invalid KLIB body {:?}: {}", error.0, error.1),
        }
    }
}

/// Check and freeze semantic facts for the body graph reachable from the source file's selected
/// KLIB declarations. Backends may later choose a target-specific subset, but they never resolve
/// member hierarchy edges or builtin implementations while doing so. Each member's builtin
/// implementations include the overrides of the target's `represented` classes below its owner,
/// as the source handoff records them.
pub(crate) fn for_checked_klib_bodies<'a>(
    source: &dyn SymbolSource,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    roots: impl IntoIterator<Item = crate::libraries::KlibBodyCallable<'a>>,
    represented: &[TypeName],
) -> Result<CheckedKlibDependencyFacts, CheckedKlibBodyError> {
    for_checked_klib_bodies_reading(source, bodies, roots, represented, &[], None)
}

/// [`for_checked_klib_bodies`] for a file that also reads the library objects `read_objects` as
/// values: each admitted object is materialized with its initialization and the members it
/// inherits, so the graph reaches their bodies as well.
pub(crate) fn for_checked_klib_bodies_reading<'a>(
    source: &dyn SymbolSource,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    roots: impl IntoIterator<Item = crate::libraries::KlibBodyCallable<'a>>,
    represented: &[TypeName],
    read_objects: &[TypeName],
    added_constructors: Option<crate::backend::target_calls::TargetAddedConstructors>,
) -> Result<CheckedKlibDependencyFacts, CheckedKlibBodyError> {
    // A source that keeps the compilation's graph extends it; any other checks a graph of its own.
    let Some(shared) = source.checked_klib_body_graph() else {
        let mut graph = BodyGraph::default();
        graph.extend(source, bodies, roots, read_objects, added_constructors)?;
        return graph.facts(source, represented);
    };
    shared.read::<BodyGraph, _, _>(|graph| {
        if let Err(error) = graph.extend(source, bodies, roots, read_objects, added_constructors) {
            // A failed walk may already have marked declarations as visited. Retry from a fresh
            // graph so another entry point cannot accept that incomplete frontier.
            *graph = BodyGraph::default();
            return Err(error);
        }
        graph.facts(source, represented)
    })
}

/// The checked body graph one compilation has walked so far. Its facts depend only on the
/// libraries and the source's own declarations, never on which root reached a body, so every
/// consumer of a compilation extends the same graph with its roots instead of walking the closure
/// again from them.
#[derive(Default)]
pub(crate) struct BodyGraph {
    /// Each reached member's builtin implementations before the target's `represented` classes
    /// complete them, in the order they were reached.
    members: Vec<ExternalCallableId>,
    implementations:
        crate::fx_hash::HashMap<ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>>,
    /// The members of `members` already completed for one target's `represented` classes.
    completed: Vec<CompletedImplementations>,
    sam_declarations:
        crate::fx_hash::HashMap<crate::ir::KlibSamKey, crate::ir::CheckedKlibSamDeclaration>,
    member_edges:
        crate::fx_hash::HashMap<crate::libraries::KlibDependencyCallable, CheckedMemberCallEdge>,
    #[cfg(test)]
    reached_constructors: crate::fx_hash::HashSet<crate::libraries::KlibDependencyCallable>,
    classifier_roots: Vec<TypeName>,
    semantic_types: Vec<Ty>,
    inherited_defaults: Vec<crate::klib_lowering::InheritedDefault>,
    read_instances: crate::fx_hash::HashSet<TypeName>,
    visited: crate::fx_hash::HashSet<crate::libraries::KlibDependencyCallable>,
    constructors: Vec<crate::libraries::KlibDependencyCallable>,
    /// Each constructor whose initialization was read: `None` once its plan was admitted, or the
    /// number of walked classifiers when its plan was declined, so a later walk that reaches more
    /// classes reads the plan again against the larger hierarchy.
    expanded: crate::fx_hash::HashMap<crate::libraries::KlibDependencyCallable, Option<usize>>,
}

struct CompletedImplementations {
    represented: Vec<TypeName>,
    through: usize,
    facts: crate::fx_hash::HashMap<ExternalCallableId, Box<[crate::fir::BuiltinImplementation]>>,
}

impl BodyGraph {
    /// Walk what `roots` and the library objects `read_objects` reach that no earlier walk did.
    fn extend<'a>(
        &mut self,
        source: &dyn SymbolSource,
        bodies: &crate::klib_libraries::KlibDeclarationBodies,
        roots: impl IntoIterator<Item = crate::libraries::KlibBodyCallable<'a>>,
        read_objects: &[TypeName],
        added_constructors: Option<crate::backend::target_calls::TargetAddedConstructors>,
    ) -> Result<(), CheckedKlibBodyError> {
        let Self {
            members,
            implementations,
            sam_declarations,
            member_edges,
            #[cfg(test)]
            reached_constructors,
            classifier_roots,
            semantic_types,
            inherited_defaults,
            read_instances,
            visited,
            constructors,
            expanded,
            ..
        } = self;
        let roots = roots.into_iter().collect::<Vec<_>>();
        for callable in &roots {
            semantic_types.extend(callable.params().iter().copied());
            semantic_types.push(callable.ret());
            semantic_types.extend(callable.type_parameters().iter().copied());
        }
        // Kotlin builds an enum's `entries` by passing its `values()` to `kotlin.enums.enumEntries`, on
        // every target: the selected declaration is the checked edge of each synthetic `entries` body.
        let entries_factory = entries_factory(source);
        let mut pending = roots
            .into_iter()
            .map(|callable| callable.identity().clone())
            .collect::<Vec<_>>();
        pending.extend(read_object_callees(
            source,
            bodies,
            entries_factory.as_ref(),
            read_objects.iter().copied(),
            read_instances,
            inherited_defaults,
        )?);
        // A constructor's initialization and the members dispatch reaches on its class are read once the
        // walk has the class hierarchy its supertype arguments are checked against, which the bodies
        // walked so far name; what they reach may name more classes, so the walk repeats until none is
        // new.
        loop {
            while let Some(identity) = next_reached(&mut pending, inherited_defaults, visited) {
                if !visited.insert(identity.clone()) {
                    continue;
                }
                // A `lateinit` property's `isInitialized` is lowered to a null check of its field:
                // its own body is never called, so the walk reaches nothing through it.
                if source
                    .external_callable_by_dependency(&identity)
                    .is_some_and(|(_, realization)| {
                        realization
                            .klib_body_callable()
                            .is_some_and(crate::klib_lowering::is_lateinit_initialization)
                    })
                {
                    continue;
                }
                // The references of the body's tree are bound now, so lowering only looks them up.
                source.bind_klib_body_references(&identity);
                let emitted =
                    crate::klib_lowering::emitted_body(bodies, &identity).map_err(|reason| {
                        CheckedKlibBodyError::Body(Box::new((identity.clone(), reason)))
                    })?;
                // A member that overrides the `invoke` of a function type draws an edge to the
                // language's declaration, whose builtin implementations the unit carries: the
                // walked function's own, and those of the local classes the body materializes.
                let overridden = bodies
                    .function(&identity)
                    .into_iter()
                    .flat_map(|(_, function)| function.overridden.iter())
                    .chain(&emitted.local_class_overridden);
                let invokes = crate::klib_lowering::function_type_invoke_targets(
                    source,
                    bodies,
                    &identity.module,
                    overridden,
                )
                .map_err(|reason| {
                    CheckedKlibBodyError::Body(Box::new((identity.clone(), reason)))
                })?;
                for invoke in invokes {
                    note_member(source, members, implementations, invoke)?;
                }
                classifier_roots.extend(bodies.type_classifiers_in_body(&identity).iter().copied());
                classifier_roots.extend(emitted.hierarchy_roots.iter().copied());
                for (signature, name) in emitted.sam_classifiers.iter().cloned() {
                    let key = (identity.module.clone(), signature.clone());
                    if sam_declarations.contains_key(&key) {
                        continue;
                    }
                    if let Some(declaration) =
                        sam_facts::freeze(source, bodies, &identity.module, &signature, name)
                    {
                        sam_declarations.insert(key, declaration);
                    }
                }
                pending.extend(bodies.direct_callees(&identity));
                pending.extend(bodies.overridden_callables(&identity));
                pending.extend(emitted.callables.iter().cloned());
                // A local class the body materializes carries the interface defaults it inherits once a
                // walked body calls a declaration one implements, as the emission closure releases them.
                inherited_defaults.extend(emitted.inherited_defaults.iter().cloned().map(
                    |(body, implemented)| crate::klib_lowering::InheritedDefault {
                        body,
                        implemented,
                    },
                ));

                // An object the body reads as a value is materialized with its initialization and the
                // members dispatch reaches, as the emission closure walks it.
                pending.extend(read_object_callees(
                    source,
                    bodies,
                    entries_factory.as_ref(),
                    emitted
                        .objects
                        .iter()
                        .filter_map(crate::klib_lowering::object_classifier),
                    read_instances,
                    inherited_defaults,
                )?);

                // A reached constructor's initialization is serialized on its owning class. These are
                // declaration facts only: common class initialization still selects executable roots.
                pending.extend(bodies.constructor_initializer_callables(
                    &identity,
                    crate::klib_lowering::EMITTED_CALL_FORMS,
                ));

                // A constructor of a class private to its library is the unit's, whether or not the
                // provider publishes the class, as the emission closure walks it.
                let provider = source.external_callable_by_dependency(&identity);
                let Some((external, realization)) = provider.filter(|_| {
                    !(bodies.is_library_private(&identity)
                        && bodies.is_lowered_by_the_unit(&identity, true))
                }) else {
                    // A constructor of a class private to its library has no provider declaration:
                    // its delegation to a public superclass constructor is the one edge to that
                    // declaration, which the class's initialization walks read from.
                    pending.extend(crate::klib_lowering::delegated_constructor_chain(
                        bodies, &identity,
                    ));
                    // A member of such a class is lowered with the class's constructors.
                    pending.extend(crate::klib_lowering::declaring_class_constructors(
                        bodies, &identity,
                    ));
                    // And the class's members are emitted whole with it.
                    pending.extend(crate::klib_lowering::declaring_class_members(
                        bodies, &identity,
                    ));
                    continue;
                };
                if realization.dependency_callable.as_ref() != Some(&identity) {
                    return Err(external.into());
                }
                // Every reached member is dispatched by the lowered body, including one with no body of
                // its own (`Iterator.next`, `Any.equals`). Its builtin implementations are a fact of the
                // declaration, under the same property-or-function name the source handoff uses.
                if realization.kind == crate::libraries::ExternalCallableKind::Member {
                    note_member(source, members, implementations, external)?;
                }
                // A target whose rewrite of this call builds constructors no serialized body names
                // (the call is `KType.arguments` where the target builds the stdlib's projection
                // list) reaches them with the call: the target's own declaration of what it adds
                // decides, so the frozen edges and the emitted roots cannot disagree.
                if let Some(added) =
                    added_constructors.filter(|added| (added.rewrites)(&realization))
                {
                    pending.extend(
                        (added.constructors)(
                            crate::resolve::ktype_selection::selected_projection_list(source)
                                .as_ref(),
                        )
                        .into_iter()
                        .filter_map(|constructor| source.external_callable(constructor))
                        .filter_map(|constructor| constructor.dependency_callable),
                    );
                }
                let Some(selected) = realization.klib_body_callable() else {
                    continue;
                };
                // A continuation interception's call expands to its coroutine class's own interception.
                match crate::klib_lowering::expansion_member(selected, bodies) {
                    Ok(member) => pending.extend(member),
                    Err(_) => return Err(external.into()),
                }
                // A counted loop over a collection's or text's indices reads the receiver's size.
                match crate::klib_lowering::indices_bound_member(selected, bodies) {
                    Ok(member) => pending.extend(member),
                    Err(_) => return Err(external.into()),
                }
                semantic_types.extend(selected.params().iter().copied());
                semantic_types.push(selected.ret());
                semantic_types.extend(selected.type_parameters().iter().copied());
                // Reaching an ordinary object member or an implicit enum accessor also reads
                // the declared instances, even when the body has no explicit instance read.
                let member_instance_owner = selected
                    .class_contract()
                    .filter(|class| {
                        selected.kind() == crate::libraries::ExternalCallableKind::Member
                            && class.declares_instances()
                            && class.emits_members()
                    })
                    .map(|class| class.classifier);
                pending.extend(read_object_callees(
                    source,
                    bodies,
                    entries_factory.as_ref(),
                    member_instance_owner.into_iter().chain(
                        selected
                            .implicit_enum_instance_class(source)
                            .map(|class| class.classifier),
                    ),
                    read_instances,
                    inherited_defaults,
                )?);
                // Emission lowers a member of an ordinary class with the class the constructors that
                // initialize it materialize, and closes their initialization with the member: the
                // members dispatch reaches on the class included.
                if let Some(class) = selected.class_contract().filter(|class| {
                    !class.is_value
                        && selected.kind() == crate::libraries::ExternalCallableKind::Member
                }) {
                    pending.extend(
                        crate::klib_lowering::initializing_constructors(class, bodies)
                            .unwrap_or_default(),
                    );
                }
                // Emission closes a constructor through the same initialization plan: superclass
                // arguments, field and block initializers, dispatched members, and a materialized
                // superclass constructor. Initializer-root symbols omit the members dispatch reaches,
                // so an override emitted with the class can call `kotlin.Any.toString` without the
                // checker ever freezing that edge.
                // An enum the walk reaches is materialized with its synthetic `entries` body, whose
                // checked edge is the selected factory whatever the target makes of the class.
                pending.extend(selected.class_contract().and_then(|class| {
                    synthetic_entries_edge(bodies, class, entries_factory.as_ref())
                }));
                if realization.kind == crate::libraries::ExternalCallableKind::Constructor {
                    constructors.push(identity.clone());
                }
                // A boxed value class's instances dispatch to its overrides, which emission walks with
                // a construction or a member of the class. An unsigned array's are frozen for every
                // target: only a target that dispatches its boxes to them walks them.
                if matches!(
                    realization.kind,
                    crate::libraries::ExternalCallableKind::Constructor
                        | crate::libraries::ExternalCallableKind::Member
                ) && selected
                    .class_contract()
                    .is_some_and(|class| class.has_unit_box() || class.is_array_value_class())
                {
                    // A class whose overrides do not authenticate is declined by emission with its
                    // own reason; there are no override edges to freeze for it.
                    if let Ok(overrides) =
                        crate::klib_lowering::value_class_overrides(selected, bodies)
                    {
                        pending.extend(overrides.into_iter().map(|value| value.identity));
                    }
                }
                #[cfg(test)]
                if realization.kind == crate::libraries::ExternalCallableKind::Constructor {
                    reached_constructors.insert(identity.clone());
                }
                if realization.kind != crate::libraries::ExternalCallableKind::Member {
                    continue;
                }
                // Every instance a member of a materialized ordinary class is called on was created by
                // that class's primary constructor, so emission materializes the class with the member
                // and closes its initialization and dispatched members. The walk reaches them the same way.
                if let Some(class) = selected.class_contract().filter(|class| {
                    !class.is_value
                        && class.kind != crate::libraries::TypeKind::Enum
                        && class.emits_members()
                }) {
                    if let Some(primary) = class.primary_constructor.clone() {
                        pending.push(crate::libraries::KlibDependencyCallable {
                            module: class.module.clone(),
                            declaration: crate::libraries::KlibDeclarationSignature::Public(
                                primary,
                            ),
                        });
                    }
                }
                let Some(crate::types::SemanticCallableOwner::Classifier(owner)) =
                    selected.declaration_owner()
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
                    // A member of a hidden class (private to its class, or nested in a private one),
                    // and a member private to its class, is published to no hierarchy, so no lookup
                    // through its owner finds it; its realization is the declaration.
                    let edge = if selected.class_contract().is_some_and(|class| class.hidden)
                        || realization.callable.visibility == crate::types::Visibility::Private
                    {
                        CheckedMemberCallEdge {
                            semantic_role: realization.callable.semantic_role,
                            overridden: realization.callable.overridden_declarations.clone(),
                        }
                    } else {
                        klib_dependency_member_call_edge(source, owner, selected.name(), external)?
                    };
                    member_edges.insert(identity, edge);
                }
            }
            let hierarchy = type_facts::freeze(
                source,
                classifier_roots.clone(),
                std::iter::empty(),
                semantic_types.clone(),
            );
            let mut expansions = 0;
            for identity in constructors.clone() {
                let walked = classifier_roots.len();
                match expanded.get(&identity) {
                    Some(None) => continue,
                    Some(Some(declined_at)) if *declined_at >= walked => continue,
                    _ => {}
                }
                expanded.insert(identity.clone(), Some(walked));
                expansions += 1;
                let Some((_, realization)) = source.external_callable_by_dependency(&identity)
                else {
                    continue;
                };
                let Some(selected) = realization.klib_body_callable() else {
                    continue;
                };
                let chain = superclass_realizations(source, bodies, &identity);
                let facts = with_chain(
                    crate::klib_lowering::KlibCalleeFacts::new([selected])
                        .with_enum_entries_factory(entries_factory.clone())
                        .with_type_oracle(&hierarchy)
                        .with_unadmitted_superclass_as_target_boundary(),
                    &chain,
                );
                // A plan that does not admit the class contributes nothing. Emission declines that
                // constructor on its own; this walk must not turn that decline into a missing
                // member-edge failure.
                let Ok(initialization) = facts.constructor_initialization(&identity, bodies) else {
                    continue;
                };
                expanded.insert(identity.clone(), None);
                pending.extend(initialization.callees().ok().flatten().unwrap_or_default());
                // A declared object or enum read by a constructor initializer is materialized even
                // when no ordinary function body contains that read.
                let objects = initialization.objects().unwrap_or_default();
                pending.extend(read_object_callees(
                    source,
                    bodies,
                    entries_factory.as_ref(),
                    objects
                        .iter()
                        .filter_map(crate::klib_lowering::object_classifier),
                    read_instances,
                    inherited_defaults,
                )?);
                // Emission emits each member dispatch reaches with the class, though no walked body
                // calls it.
                pending.extend(initialization.dispatched_members().unwrap_or_default());
                // The interface defaults the class inherits wait, as an object's do, for a walked
                // body to call a declaration one implements, as emission holds them.
                inherited_defaults.extend(initialization.inherited_defaults().unwrap_or_default());
            }
            if expansions == 0 {
                break;
            }
        }
        // Range realization calls `Comparable.compareTo` on its own for a body's membership in a range
        // the `Comparable` `rangeTo` builds (`IrRangeRuntime`); no body calls it.
        if let Some(compare_to) = crate::resolve::range_runtime::comparable_compare_to(source) {
            note_member(source, members, implementations, compare_to.function)?;
        }
        // Range realization widens a mixed-width unsigned membership's operands with the selected
        // conversion members; no body calls them.
        for widening in crate::resolve::range_runtime::unsigned_widenings(source) {
            note_member(source, members, implementations, widening.function.function)?;
        }
        // A target reads an asserted erased generic number through the selected `Number` member
        // conversions (`IrNumberRuntime`); no body calls them.
        for conversion in crate::resolve::number_runtime::conversions(source) {
            note_member(
                source,
                members,
                implementations,
                conversion.function.function,
            )?;
        }
        Ok(())
    }

    /// The facts of everything walked so far, with each member's builtin implementations completed
    /// by the overrides of the target's `represented` classes below its owner.
    fn facts(
        &mut self,
        source: &dyn SymbolSource,
        represented: &[TypeName],
    ) -> Result<CheckedKlibDependencyFacts, CheckedKlibBodyError> {
        let slot = match self
            .completed
            .iter()
            .position(|done| done.represented == represented)
        {
            Some(slot) => slot,
            None => {
                self.completed.push(CompletedImplementations {
                    represented: represented.to_vec(),
                    through: 0,
                    facts: crate::fx_hash::HashMap::default(),
                });
                self.completed.len() - 1
            }
        };
        let done = &mut self.completed[slot];
        let overrides = crate::resolve::RepresentedOverrides::new(source, represented);
        for &member in &self.members[done.through..] {
            let complete = overrides.complete(member, &self.implementations[&member])?;
            record_implementations(&mut done.facts, member, complete)?;
        }
        done.through = self.members.len();
        let type_hierarchy = type_facts::freeze(
            source,
            self.classifier_roots.clone(),
            std::iter::empty(),
            self.semantic_types.clone(),
        );
        let facts = CheckedKlibDependencyFacts::new(
            done.facts.clone(),
            self.member_edges.clone(),
            Some(type_hierarchy),
        )
        .with_sam_declarations(self.sam_declarations.clone())
        .with_enum_entries_factory(entries_factory(source));
        #[cfg(test)]
        let mut facts = facts;
        #[cfg(test)]
        for constructor in &self.reached_constructors {
            facts.record_reached_constructor(constructor.clone());
        }
        Ok(facts)
    }
}

/// Record `member`'s builtin implementations, before the target completes them, the first time a
/// walk reaches it.
fn note_member(
    source: &dyn SymbolSource,
    members: &mut Vec<ExternalCallableId>,
    implementations: &mut crate::fx_hash::HashMap<
        ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    >,
    member: ExternalCallableId,
) -> Result<(), ExternalCallableId> {
    if let std::collections::hash_map::Entry::Vacant(slot) = implementations.entry(member) {
        slot.insert(crate::resolve::builtin_implementation::for_external_member(
            source, member,
        )?);
        members.push(member);
    }
    Ok(())
}

/// The selected `enumEntries` factory: the checked edge of each synthetic `entries` body.
fn entries_factory(source: &dyn SymbolSource) -> Option<crate::libraries::KlibDependencyCallable> {
    crate::resolve::enum_entries_factory::selected(source)
        .and_then(|factory| source.external_callable(factory.function))
        .and_then(|realization| realization.dependency_callable)
}

/// Declarations the emission closure reaches through the library objects `objects` names: each
/// admitted object's initialization, with the members dispatch reaches, and those of the objects
/// that initialization reads in turn. An object no unit admits contributes nothing.
/// The next declaration to walk. When none is pending, the inherited interface defaults whose
/// implemented declarations a walked body now calls are released, as emission releases them.
fn next_reached(
    pending: &mut Vec<crate::libraries::KlibDependencyCallable>,
    defaults: &mut Vec<crate::klib_lowering::InheritedDefault>,
    visited: &crate::fx_hash::HashSet<crate::libraries::KlibDependencyCallable>,
) -> Option<crate::libraries::KlibDependencyCallable> {
    loop {
        if let Some(next) = pending.pop() {
            return Some(next);
        }
        let (released, waiting): (Vec<_>, Vec<_>) =
            std::mem::take(defaults).into_iter().partition(|default| {
                default
                    .implemented
                    .iter()
                    .any(|callee| visited.contains(callee))
            });
        *defaults = waiting;
        if released.is_empty() {
            return None;
        }
        pending.extend(released.into_iter().map(|default| default.body));
    }
}

fn read_object_callees(
    source: &dyn SymbolSource,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    entries_factory: Option<&crate::libraries::KlibDependencyCallable>,
    objects: impl IntoIterator<Item = TypeName>,
    seen: &mut crate::fx_hash::HashSet<TypeName>,
    defaults: &mut Vec<crate::klib_lowering::InheritedDefault>,
) -> Result<Vec<crate::libraries::KlibDependencyCallable>, ExternalCallableId> {
    let mut callees = Vec::new();
    let mut pending = objects.into_iter().collect::<Vec<_>>();
    while let Some(object) = pending.pop() {
        let Some(class) = Some(object)
            .filter(|classifier| seen.insert(*classifier))
            .and_then(|classifier| source.klib_body_class_contract(classifier))
        else {
            continue;
        };
        if class.is_array_value_class() {
            // An unsigned array the source holds dispatches to its class's overrides.
            callees.extend(array_class_override_callees(source, bodies, &class)?);
            continue;
        }
        if !(class.declares_instances() && class.emits_members()) {
            continue;
        }
        callees.extend(synthetic_entries_edge(bodies, &class, entries_factory));
        let Some(primary) = class.primary_constructor.clone() else {
            continue;
        };
        let constructor = crate::libraries::KlibDependencyCallable {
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
            callees.extend(initialization);
        }
        // The emitted dispatch table may reach an inherited class body that no initializer
        // calls and that the class does not declare. Freeze the same edges emission walks.
        callees.extend(
            facts
                .declared_instances_dispatched_members(&class, bodies)
                .unwrap_or_default(),
        );
        // The interface defaults the object inherits wait for a walked body to call a declaration
        // they implement, as emission releases them.
        defaults.extend(
            facts
                .object_inherited_defaults(&class, bodies)
                .unwrap_or_default(),
        );
        pending.extend(
            facts
                .declared_instances_objects(&class, bodies)
                .unwrap_or_default()
                .iter()
                .filter_map(crate::klib_lowering::object_classifier),
        );
    }
    Ok(callees)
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

/// Record a member's complete builtin implementations; two different answers for one member are
/// an inconsistent graph.
fn record_implementations(
    facts: &mut crate::fx_hash::HashMap<
        ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    >,
    member: ExternalCallableId,
    implementations: Box<[crate::fir::BuiltinImplementation]>,
) -> Result<(), ExternalCallableId> {
    match facts.entry(member) {
        std::collections::hash_map::Entry::Occupied(existing)
            if existing.get() != &implementations =>
        {
            Err(member)
        }
        std::collections::hash_map::Entry::Occupied(_) => Ok(()),
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(implementations);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::EmptySymbolSource;
    use crate::types::{wk, SemanticCallRole};

    #[test]
    fn klib_edge_facts_preserve_the_exact_builtin_declaration() {
        let source = EmptySymbolSource;
        let (functions, _) = crate::symbol_resolver::declared_member_declarations(
            &source,
            Ty::obj_name(wk::any()),
            "toString",
        )
        .into_parts();
        let [declaration] = functions.overloads.as_slice() else {
            panic!("the core model declares one Any.toString member");
        };
        let identity = declaration
            .callable
            .external_identity
            .expect("the core declaration has a stable identity");

        let edge = klib_dependency_member_call_edge(&source, wk::any(), "toString", identity)
            .expect("the exact hierarchy declaration is checked");

        assert_eq!(
            edge.semantic_role,
            Some(SemanticCallRole::KotlinAnyToString)
        );
        assert!(edge.overridden.is_empty());
        assert_eq!(
            klib_dependency_member_call_edge(
                &source,
                wk::any(),
                "toString",
                ExternalCallableId::from_raw(u32::MAX),
            ),
            Err(ExternalCallableId::from_raw(u32::MAX))
        );
    }
}

#[cfg(test)]
mod shared_library_tests;
