//! Checked member-call facts for declarations selected by serialized KLIB bodies.

mod sam_facts;
mod type_facts;
mod walked_declaration;

use crate::fir::ExternalCallableId;
use crate::ir::{CheckedKlibDependencyFacts, CheckedMemberCallEdge};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};
#[cfg(test)]
use walked_declaration::klib_dependency_member_call_edge;
use walked_declaration::{superclass_realizations, with_chain};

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

/// How many declaration and object records `source`'s walk memo holds.
#[cfg(test)]
pub(crate) fn kept_walk_records(source: &dyn SymbolSource) -> (usize, usize) {
    source.declaration_walk_memo().map_or((0, 0), |slot| {
        slot.get::<walked_declaration::WalkMemo>().len()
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
        let memo = source
            .declaration_walk_memo()
            .map(|slot| slot.get::<walked_declaration::WalkMemo>());
        let entries_factory = entries_factory.as_ref();
        let mut objects = walked_declaration::ObjectReader {
            source,
            bodies,
            entries_factory,
            memo,
            seen: read_instances,
        };
        pending.extend(objects.read(read_objects.iter().copied(), inherited_defaults)?);
        // A constructor's initialization and the members dispatch reaches on its class are read once the
        // walk has the class hierarchy its supertype arguments are checked against, which the bodies
        // walked so far name; what they reach may name more classes, so the walk repeats until none is
        // new.
        loop {
            while let Some(identity) = next_reached(&mut pending, inherited_defaults, visited) {
                if !visited.insert(identity.clone()) {
                    continue;
                }
                let walked = match memo.and_then(|memo| memo.declarations.get(&identity)) {
                    Some(walked) => walked,
                    None => {
                        let walked =
                            walked_declaration::walk(source, bodies, entries_factory, &identity)?;
                        match memo {
                            Some(memo) => memo.declarations.keep(identity.clone(), walked),
                            None => std::sync::Arc::new(walked),
                        }
                    }
                };
                classifier_roots.extend_from_slice(&walked.classifier_roots);
                for (key, declaration) in &walked.sam_declarations {
                    sam_declarations
                        .entry(key.clone())
                        .or_insert_with(|| declaration.clone());
                }
                pending.extend_from_slice(&walked.callees);
                inherited_defaults.extend_from_slice(&walked.inherited_defaults);
                pending.extend(objects.read(walked.objects.iter().copied(), inherited_defaults)?);
                pending.extend_from_slice(&walked.initializer_callees);
                for (member, facts) in &walked.members {
                    if let std::collections::hash_map::Entry::Vacant(slot) =
                        implementations.entry(*member)
                    {
                        slot.insert(facts.clone());
                        members.push(*member);
                    }
                }
                pending.extend(walked_declaration::target_added_constructors(
                    source,
                    added_constructors,
                    &identity,
                ));
                semantic_types.extend_from_slice(&walked.semantic_types);
                pending.extend(
                    objects.read(walked.instance_objects.iter().copied(), inherited_defaults)?,
                );
                pending.extend_from_slice(&walked.instance_callees);
                if walked.constructor {
                    constructors.push(identity.clone());
                    #[cfg(test)]
                    reached_constructors.insert(identity.clone());
                }
                if let Some(edge) = &walked.member_edge {
                    member_edges.insert(identity, edge.clone());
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
                        .with_enum_entries_factory(entries_factory.cloned())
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
                let constructed = initialization.objects().unwrap_or_default();
                pending.extend(
                    objects.read(
                        constructed
                            .iter()
                            .filter_map(crate::klib_lowering::object_classifier),
                        inherited_defaults,
                    )?,
                );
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
