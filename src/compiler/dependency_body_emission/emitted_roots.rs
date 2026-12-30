//! Exact ordinary dependency declarations referenced by structurally emitted expression bodies.

use crate::backend::CheckedIrFile;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, IrCheckedOperation, IrExpr, IrFile};
use crate::klib_libraries::{KlibDeclarationBodies, KlibIntrinsicFacts};
use crate::klib_lowering::DeclaredInstancesInitialization;
use crate::libraries::{
    ExternalCallableKind, ExternalCallableRealization, KlibBodyCallable, KlibDependencyCallable,
    SemanticPlatform,
};
use std::collections::VecDeque;

/// The exact external callable declarations reached from emitted expression roots. The frozen
/// callable inventory includes expression-arena nodes left behind by earlier rewrites; those nodes
/// are declaration evidence, not executable uses, and must not cause intrinsic support emission.
pub(super) fn emitted_dependency_targets(
    ir: &IrFile,
    mut property_accessor: impl FnMut(
        crate::fir::ExternalPropertyId,
        bool,
    ) -> Result<Option<crate::fir::ExternalCallableId>, String>,
) -> Result<Vec<(crate::ir::ExprId, crate::fir::ExternalCallableId, bool)>, String> {
    let mut targets = Vec::new();
    for expression in crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
    {
        match ir.expr(expression) {
            IrExpr::Call { callee, .. } => {
                if let Callee::External { target, .. } = &**callee {
                    targets.push((expression, *target, false));
                }
            }
            IrExpr::New {
                external_target: Some(target),
                ..
            } => targets.push((expression, *target, true)),
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::ExternalPropertyRead { target, .. } => {
                    if let Some(callable) = property_accessor(*target, false)? {
                        targets.push((expression, callable, false));
                    }
                }
                IrCheckedOperation::ExternalPropertyWrite { target, .. } => {
                    if let Some(callable) = property_accessor(*target, true)? {
                        targets.push((expression, callable, false));
                    }
                }
                IrCheckedOperation::PropertyReference {
                    target: crate::fir::FirPropertyReferenceTarget::External { getter, setter, .. },
                    ..
                } => {
                    let accessors = std::iter::once((getter, false))
                        .chain(setter.iter().map(|setter| (setter, true)));
                    for (accessor, write) in accessors {
                        let crate::fir::FirPropertyTarget::External { property, .. } = &**accessor
                        else {
                            continue;
                        };
                        if let Some(callable) = property_accessor(*property, write)? {
                            targets.push((expression, callable, false));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(targets)
}

/// The exact external callables `source` emits a use of, its property reads and writes through
/// their selected accessors, and its property references through the accessors they call.
fn emitted_file_targets(
    source: &CheckedIrFile<'_>,
) -> Result<Vec<(crate::ir::ExprId, crate::fir::ExternalCallableId, bool)>, String> {
    emitted_dependency_targets(&source.ir, |property, setter| {
        let property = source
            .callables
            .property(property)
            .ok_or("an emitted dependency property has no frozen fact")?;
        if setter {
            property
                .setter
                .map(Some)
                .ok_or("an emitted dependency property write has no selected setter".to_owned())
        } else {
            Ok(Some(property.getter))
        }
    })
}

/// The dependency declarations `source` emits a use of.
pub(super) fn emitted_dependency_callables(
    source: &CheckedIrFile<'_>,
) -> Result<HashSet<KlibDependencyCallable>, String> {
    Ok(emitted_file_targets(source)?
        .into_iter()
        .filter_map(|(_, target, _)| {
            source
                .callables
                .callable(target)
                .and_then(|callable| callable.dependency_callable.clone())
        })
        .collect())
}

/// The members `source` calls with arguments left out whose defaults a declaration owns, by the
/// identity of that declaration: each is reached through the entry that fills the defaults in,
/// then dispatches on the receiver, as kotlinc's caller-side module builds it from the defaults
/// the KLIB declares.
pub(super) fn omitted_default_members(
    source: &CheckedIrFile<'_>,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let mut members = Vec::new();
    for expression in crate::ir::emitted_body_roots(&source.ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(&source.ir, root))
    {
        let IrExpr::Call { callee, .. } = source.ir.expr(expression) else {
            continue;
        };
        let Callee::External {
            target,
            default_provider,
            defaults,
            ..
        } = &**callee
        else {
            continue;
        };
        if defaults.is_empty() {
            continue;
        }
        let provider = source
            .callables
            .callable(default_provider.unwrap_or(*target))
            .ok_or("a call omitting arguments has no frozen provider fact")?;
        if !provider.is_member_function() {
            continue;
        }
        let Some(identity) = provider.dependency_callable.clone() else {
            continue;
        };
        if !members.contains(&identity) {
            members.push(identity);
        }
    }
    Ok(members)
}

/// The dependency interface members the classes of `ir` inherit with a body and do not override.
/// A target that dispatches through interface records calls each of them from its class's record,
/// so they are emitted uses even though no expression of the file calls them.
pub(super) fn emitted_inherited_default_targets(
    ir: &IrFile,
) -> impl Iterator<Item = crate::fir::ExternalCallableId> + '_ {
    ir.classes
        .iter()
        .filter(|class| !class.is_interface)
        .flat_map(|class| {
            ir.inherited_defaults
                .get(&class.fq_name_id())
                .into_iter()
                .flatten()
        })
        .filter_map(|default| match default.body {
            crate::fir::InheritedDefaultBody::DependencyInterfaceMethod(declaration)
            | crate::fir::InheritedDefaultBody::DependencyHolder(declaration) => Some(declaration),
            crate::fir::InheritedDefaultBody::Module
            | crate::fir::InheritedDefaultBody::JavaDefaultMethod => None,
        })
}

/// The dependency interface defaults the emitted bodies of `ir` enter through a `super` call: the
/// call runs the body of the declaration it selected, an emitted use no dispatch record names. A
/// call into a class that delegates the member runs that class's forwarder instead.
pub(super) fn emitted_super_default_targets(
    ir: &IrFile,
) -> impl Iterator<Item = crate::fir::ExternalCallableId> + '_ {
    crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::Super {
                    declaration: Some(crate::fir::ResolvedFunctionOverrideTarget::External(target)),
                    forwarder: None,
                    ..
                } => Some(*target),
                _ => None,
            },
            _ => None,
        })
}

/// The declarations a unit's closure freezes.
pub(super) struct FrozenClosure {
    pub(super) declarations: Vec<(crate::fir::ExternalCallableId, ExternalCallableRealization)>,
    pub(super) js_externals:
        HashMap<KlibDependencyCallable, crate::klib_lowering::js_externals::JsExternalDeclaration>,
    /// Edges that authorize a provider call of a member realized outside the unit. Function edges
    /// are the ones the checker froze. An accessor has no function-hierarchy edge; the closure's
    /// empty edge is the authorization the provider call consumes.
    pub(super) authorized_member_edges:
        HashMap<KlibDependencyCallable, crate::klib_lowering::CallEdge>,
    /// The getter that bounds a counted loop over the indices each reached `indices` getter is.
    pub(super) indices_bounds: HashMap<KlibDependencyCallable, KlibDependencyCallable>,
    /// The library objects whose values the closure's bodies read, which the unit materializes.
    pub(super) read_classes: Vec<crate::libraries::KlibBodyClassContract>,
    /// Members of a materialized class or object that dispatch reaches, whose bodies the unit
    /// emits although no walked body calls them directly.
    pub(super) dispatched: Vec<KlibDependencyCallable>,
    /// The classes declaring a private member a class nested in them calls, which the unit
    /// materializes to emit that member.
    pub(super) private_member_classes: Vec<crate::libraries::KlibBodyClassContract>,
    /// The interface defaults an object inherits that a walked body reached: the object declares
    /// and emits exactly these.
    pub(super) object_defaults: Vec<KlibDependencyCallable>,
}

/// Where a unit's closure starts: the callables the emitted source selects, and the library
/// objects it reads as values.
pub(super) struct ClosureRoots<'r, 'a> {
    pub(super) callables: &'r [KlibBodyCallable<'a>],
    pub(super) objects: &'r [crate::libraries::KlibBodyClassContract],
    /// The unsigned array classes the emitted source holds a value of, whose overrides the unit
    /// emits for a target that dispatches a boxed array to them.
    pub(super) boxed_arrays: &'r [crate::types::TypeName],
    /// The dependency members the emitted source calls through dispatch, which release the
    /// inherited defaults implementing them as a walked body's call does.
    pub(super) dispatched_calls: &'r HashSet<KlibDependencyCallable>,
    /// The prepared inline-function copies a call of a suspend inline function expands from.
    pub(super) expansion_copies: &'r KlibDeclarationBodies,
    /// The bodyless members whose omitted defaults the unit reaches through a forwarder: each is
    /// declared like a callee, so lowering finds its frozen declaration.
    pub(super) forwarded: &'r [KlibDependencyCallable],
}

/// Freeze declaration contracts along the exact producer graph before ordinary body lowering.
/// A body-bearing callee cannot regain the legacy header-only path merely because source FIR did
/// not also select it. Intrinsic/bodyless leaves retain their separately authenticated boundary.
pub(super) fn declarations(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    intrinsics: &KlibIntrinsicFacts,
    roots: ClosureRoots<'_, '_>,
    externals: &HashMap<KlibDependencyCallable, super::EmittedDependencyCallable>,
    capabilities: &super::DependencyLeafCapabilities<'_>,
    requires_ordinary: bool,
) -> Result<FrozenClosure, String> {
    // Each callee, with the materialized class whose member's body calls it.
    let root_objects = roots.objects;
    let expansion_copies = roots.expansion_copies;
    let mut visited = HashSet::default();
    let mut js_externals = HashMap::default();
    let mut authorized_member_edges = HashMap::default();
    let mut indices_bounds = HashMap::default();
    let mut state = ClosureState {
        pending: roots
            .callables
            .iter()
            .map(|root| (root.identity().clone(), None))
            .collect(),
        declarations: Vec::new(),
        declared: HashSet::default(),
        objects: HashSet::default(),
        read_classes: root_objects.to_vec(),
        dispatched: HashSet::default(),
        private_member_classes: Vec::new(),
        emitted_defaults: roots
            .callables
            .iter()
            .filter(|root| {
                root.kind() == ExternalCallableKind::Member
                    && root
                        .class_contract()
                        .is_some_and(crate::libraries::KlibBodyClassContract::emits_default_members)
            })
            .map(|root| root.identity().clone())
            .collect(),
        inherited_defaults: Vec::new(),
        object_defaults: HashSet::default(),
        dispatched_calls: roots.dispatched_calls,
        capabilities,
    };
    // A forwarded member is called by the forwarder entry, never walked: its declaration is
    // evidence the unit needs, as a class's declaration evidence is.
    for member in roots.forwarded {
        if !state.declared.insert(member.clone()) {
            continue;
        }
        let provided = platform
            .external_callable_by_dependency(member)
            .ok_or_else(|| format!("a forwarded KLIB member has no provider: {member:?}"))?;
        // An interface member is reached through the interface's own dispatch declaration.
        let of_interface = provided
            .1
            .klib_body_callable()
            .and_then(|callable| callable.class_contract())
            .is_some_and(|class| class.kind == crate::libraries::TypeKind::Interface);
        if !of_interface {
            state.declarations.push(provided);
        }
    }
    // An object the emitted source reads as a value is materialized as one a body reads.
    for class in root_objects {
        walk_declared_instances(
            platform,
            bodies,
            capabilities.callees,
            class.clone(),
            &mut state,
        )?;
    }
    if capabilities.target_boxes_arrays_by_overrides {
        for &classifier in roots.boxed_arrays {
            walk_array_class_overrides(platform, bodies, classifier, &mut state)?;
        }
    }
    while let Some((identity, member_class)) = next_pending(&mut state, &mut visited) {
        if !visited.insert(identity.clone()) {
            // A private member is emitted once, with the first class that reached it. Another
            // class that calls it from outside its declaring class still needs that class
            // declared for the call.
            if let Some(caller) = member_class {
                let unprovided = platform
                    .external_callable_by_dependency(&identity)
                    .is_none()
                    && !externals.contains_key(&identity);
                if let Some(declaring) = unprovided
                    .then(|| private_member_class(platform, bodies, &identity, caller.clone()))
                    .flatten()
                    .filter(|declaring| declaring.classifier != caller.classifier)
                {
                    if !state
                        .private_member_classes
                        .iter()
                        .any(|known| known.classifier == declaring.classifier)
                    {
                        state.private_member_classes.push(declaring);
                    }
                }
            }
            continue;
        }
        // A constructor or member of an external class private to its file is the host's own: it
        // is called as the JavaScript operation it names, and its class is never materialized.
        if capabilities.target_imports_js_externals && !externals.contains_key(&identity) {
            if let Some(contract) =
                crate::klib_lowering::js_externals::authenticate_file_private_class_member(
                    platform, bodies, &identity,
                )
                .map_err(|reason| {
                    format!(
                        "an invalid KLIB JavaScript external declaration {identity:?}: {reason:?}"
                    )
                })?
            {
                js_externals.insert(identity, contract);
                continue;
            }
        }
        // A private member of a materialized class has no provider declaration; the member calling it
        // authenticates its class, and it is emitted as that member is. So has an internal member,
        // or a member of an internal class, which a body of its library calls from any class or
        // from a top-level function.
        let unprovided = platform
            .external_callable_by_dependency(&identity)
            .is_none()
            && !externals.contains_key(&identity);
        if let Some(class) = unprovided
            .then(|| match member_class.clone() {
                Some(caller) => private_member_class(platform, bodies, &identity, caller.clone())
                    .map(|declaring| (Some(caller), declaring)),
                None => unpublished_member_class(platform, bodies, &identity)
                    .map(|declaring| (None, declaring)),
            })
            .flatten()
            .map(|(caller, declaring)| {
                // A member of the caller's own materialized class is emitted with it. An
                // interface's private member is no member of the caller's own class: the caller
                // emits no members, so the class is recorded for it.
                if caller.as_ref().is_none_or(|caller| {
                    declaring.classifier != caller.classifier || !caller.emits_members()
                }) && !state
                    .private_member_classes
                    .iter()
                    .any(|known| known.classifier == declaring.classifier)
                {
                    state.private_member_classes.push(declaring.clone());
                }
                declaring
            })
        {
            let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
            state.pending.extend(
                emitted
                    .callables
                    .iter()
                    .cloned()
                    .map(|callee| (callee, Some(class.clone()))),
            );
            read_values(
                platform,
                bodies,
                capabilities.callees,
                &identity.module,
                &emitted.objects,
                &mut state,
            )?;
            hold_local_class_defaults(&mut state, &emitted.inherited_defaults);
            continue;
        }
        if capabilities.target_imports_js_externals && !externals.contains_key(&identity) {
            if let Some(contract) =
                crate::klib_lowering::js_externals::authenticate_file_private_global(
                    platform, bodies, &identity,
                )
                .map_err(|reason| {
                    format!(
                        "an invalid KLIB JavaScript external declaration {identity:?}: {reason:?}"
                    )
                })?
            {
                js_externals.insert(identity, contract);
                continue;
            }
        }
        // A top-level function private to its file, or a member of a class private to its
        // library, has no provider declaration either; only a body of its own module calls it, and
        // it is emitted with that body. One an earlier unit already emitted is that unit's export
        // instead, an exact external edge which keeps its declaration authentication below.
        // So has an internal top-level function the library's metadata does not publish.
        let unpublished_internal = bodies.is_internal_top_level_function(&identity)
            && platform
                .external_callable_by_dependency(&identity)
                .is_none();
        // A synthetic accessor the library generated for an inline function is a member of its
        // class that the metadata does not publish. It is emitted with the class its owner
        // names, whose private members its body reaches.
        if bodies.is_synthetic_accessor(&identity)
            && platform
                .external_callable_by_dependency(&identity)
                .is_none()
            && !externals.contains_key(&identity)
        {
            let owner = synthetic_accessor_owner(platform, bodies, &identity);
            // The class is materialized with the accessor, which reads its private members.
            if let Some(class) = &owner {
                if !state
                    .private_member_classes
                    .iter()
                    .any(|known| known.classifier == class.classifier)
                {
                    state.private_member_classes.push(class.clone());
                }
            }
            let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
            state.pending.extend(
                emitted
                    .callables
                    .iter()
                    .cloned()
                    .map(|callee| (callee, owner.clone())),
            );
            read_values(
                platform,
                bodies,
                capabilities.callees,
                &identity.module,
                &emitted.objects,
                &mut state,
            )?;
            hold_local_class_defaults(&mut state, &emitted.inherited_defaults);
            continue;
        }
        // A private member the provider published (the storage a target lays out itself, or an
        // external its runtime implements) is not emitted from its body: its declaration is the
        // leaf the walk records below.
        if (bodies.is_library_private(&identity) || unpublished_internal)
            && !externals.contains_key(&identity)
            && bodies.is_lowered_by_the_unit(
                &identity,
                platform
                    .external_callable_by_dependency(&identity)
                    .is_some(),
            )
        {
            let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
            state.pending.extend(
                emitted
                    .callables
                    .iter()
                    .cloned()
                    .map(|callee| (callee, None)),
            );
            // A private class's constructor delegates to a public superclass constructor, which
            // no call of its body names.
            state.pending.extend(
                crate::klib_lowering::delegated_constructor_chain(bodies, &identity)
                    .into_iter()
                    .map(|superclass| (superclass, None)),
            );
            // A member of a class private to its library is lowered with the class's constructors.
            state.pending.extend(
                crate::klib_lowering::declaring_class_constructors(bodies, &identity)
                    .into_iter()
                    .map(|constructor| (constructor, None)),
            );
            // And the class's own members, which it is lowered with whole.
            state.pending.extend(
                crate::klib_lowering::declaring_class_members(bodies, &identity)
                    .into_iter()
                    .map(|member| (member, None)),
            );
            read_values(
                platform,
                bodies,
                capabilities.callees,
                &identity.module,
                &emitted.objects,
                &mut state,
            )?;
            hold_local_class_defaults(&mut state, &emitted.inherited_defaults);
            continue;
        }
        // Positive common-lowering capability, never a missing-provider fallback. Earlier emitted
        // exports remain exact external edges and retain their declaration authentication.
        let dispatched_member = state.dispatched.contains(&identity);
        if !externals.contains_key(&identity)
            && !dispatched_member
            && capabilities.folds_common_builtin(&identity)
        {
            continue;
        }
        // Intrinsic support already admits body-bearing raw headers without a source/provider
        // selection. Optional enrichment does not invent a primitive on a miss. Ordinary bodies,
        // retained exports, and target-intrinsic/bodyless leaves still require their provider.
        let raw_header_capability = !requires_ordinary
            && !externals.contains_key(&identity)
            && intrinsics.get(&identity).is_none()
            && bodies.function_has_body(&identity) == Some(true);
        let known_target = capabilities
            .callees
            .target_intrinsic(&identity, bodies, capabilities.target_realizes_intrinsic)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?;
        let known_callable = capabilities
            .callees
            .target_callable(&identity, bodies, capabilities.target_realizes_callable)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?;
        let (declaration_target, realization) =
            match platform.external_callable_by_dependency(&identity) {
                Some(declaration) => declaration,
                None if raw_header_capability && known_target.is_none() && !known_callable => {
                    let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
                    state.pending.extend(
                        emitted
                            .callables
                            .iter()
                            .cloned()
                            .map(|callee| (callee, None)),
                    );
                    read_values(
                        platform,
                        bodies,
                        capabilities.callees,
                        &identity.module,
                        &emitted.objects,
                        &mut state,
                    )?;
                    hold_local_class_defaults(&mut state, &emitted.inherited_defaults);
                    continue;
                }
                None => {
                    return Err(format!(
                    "a KLIB dependency has no required exact provider declaration: {identity:?}"
                ))
                }
            };
        if realization.dependency_callable.as_ref() != Some(&identity) {
            return Err("an ordinary KLIB body provider changed its exact identity".to_owned());
        }
        let selected = realization
            .klib_body_callable()
            .ok_or("a dependency provider has no KLIB body contract")?;
        if capabilities.target_imports_js_externals && !externals.contains_key(&identity) {
            if let Some(contract) = crate::klib_lowering::js_externals::authenticate(
                platform, bodies, selected,
            )
            .map_err(|reason| {
                format!("an invalid KLIB JavaScript external declaration {identity:?}: {reason:?}")
            })? {
                js_externals.insert(identity, contract);
                state.declarations.push((declaration_target, realization));
                continue;
            }
        }
        // An enum class's implicit `values`, `valueOf` or `entries` is realized by the common
        // enum realization of its class, which the unit builds from the class's initialization.
        if let Some(class) = implicit_enum_member_class(platform, selected) {
            if !(state.capabilities.target_represents_classifier)(class.classifier)
                && !state.capabilities.unit.reads_realized(class.classifier)
            {
                read_class(platform, bodies, capabilities.callees, class, &mut state)?;
            }
            state.declarations.push((declaration_target, realization));
            continue;
        }
        let superclasses = superclass_realizations(platform, bodies, &identity);
        let facts = with_realized_declarations(
            capabilities.callees.with_declaration(selected),
            &superclasses,
        );
        // A continuation interception expands to its coroutine class's own interception, which
        // the expansion calls in its stead: the closure reaches that member, never the
        // intrinsic's excluded body. The intrinsic's declaration is what selects the expansion.
        if let Some(member) = crate::klib_lowering::expansion_member(selected, bodies)
            .map_err(|reason| format!("an invalid continuation interception: {reason:?}"))?
        {
            state.pending.push_back((member, None));
            state.declarations.push((declaration_target, realization));
            continue;
        }
        // `isInitialized` of a `lateinit` property is lowered to a null check of its field, so
        // its own body is never emitted or reached.
        if crate::klib_lowering::is_lateinit_initialization(selected) {
            state.declarations.push((declaration_target, realization));
            continue;
        }
        // A counted loop over a collection's or text's indices reads the receiver's size, which
        // the loop's lowering calls in its place.
        if let Some(member) = crate::klib_lowering::indices_bound_member(selected, bodies)
            .map_err(|reason| format!("an invalid indices bound: {reason:?}"))?
        {
            indices_bounds.insert(identity.clone(), member.clone());
            state.pending.push_back((member, None));
        }
        let retained = externals
            .get(&identity)
            .and_then(|external| external.constructor_initializer_target());
        if let Some(target) = retained {
            if target != declaration_target {
                return Err("an emitted initializer changed its rebound provider handle".into());
            }
            if !facts
                .authenticates_retained_constructor(&identity, bodies)
                .map_err(|reason| {
                    format!("an invalid retained constructor declaration: {reason:?}")
                })?
            {
                return Err("an emitted initializer lost its constructor declaration".into());
            }
            state.declarations.push((declaration_target, realization));
            continue;
        }
        let constructor = facts
            .authenticates_constructor(&identity, bodies)
            .map_err(|reason| format!("an invalid constructor declaration: {reason:?}"))?;
        if constructor {
            let initialization = facts
                .constructor_initialization(&identity, bodies)
                .map_err(|reason| format!("an invalid class initialization: {reason:?}"))?;
            if let Some(callees) = initialization
                .callees()
                .map_err(|reason| format!("an invalid class initialization: {reason:?}"))?
            {
                // The initialization reads the class's private members as its members do.
                let member_class = selected
                    .class_contract()
                    .filter(|class| class.emits_members())
                    .cloned();
                state.pending.extend(
                    callees
                        .into_iter()
                        .map(|callee| (callee, member_class.clone())),
                );
                // And the objects it reads are materialized with the class.
                let objects = initialization
                    .objects()
                    .map_err(|reason| format!("an invalid class initialization: {reason:?}"))?;
                read_values(
                    platform,
                    bodies,
                    &facts,
                    &identity.module,
                    &objects,
                    &mut state,
                )?;
            } else if let Some(callees) = facts
                .target_class_constructor_callees(&identity, bodies)
                .map_err(|reason| format!("an invalid target class constructor: {reason:?}"))?
            {
                // A class the target lays out runs this constructor's own statements at each
                // caller, which reach their callees as a body's calls do.
                state
                    .pending
                    .extend(callees.into_iter().map(|callee| (callee, None)));
            }
            let dispatched = initialization
                .dispatched_members()
                .map_err(|reason| format!("an invalid class member: {reason:?}"))?;
            // Each is emitted with the class: a member the class inherits implements interface
            // declarations only dispatch reaches, and no body calls it.
            let member_class = selected
                .class_contract()
                .filter(|class| class.emits_members())
                .cloned();
            state.enqueue_dispatched(dispatched, member_class.as_ref());
            // Its inherited interface defaults wait, as an object's do, for a walked body to call
            // a declaration one implements.
            for default in initialization
                .inherited_defaults()
                .map_err(|reason| format!("an invalid class member: {reason:?}"))?
            {
                hold_inherited_default(&mut state, default, member_class.clone());
            }
            // The declarations the class's initialization names without emitting them.
            for declaration in initialization
                .declaration_evidence()
                .map_err(|reason| format!("an invalid class declaration: {reason:?}"))?
            {
                if !state.declared.insert(declaration.clone()) {
                    continue;
                }
                match platform.external_callable_by_dependency(&declaration) {
                    Some(provided) => state.declarations.push(provided),
                    // A member its library's metadata does not publish (private, internal, or of
                    // an internal class) has no provider record: it is emitted with its class
                    // when a body of the library reaches it, so it is no evidence to freeze.
                    None if is_unpublished_declaration(bodies, &declaration) => {}
                    None => {
                        return Err(format!(
                            "a KLIB declaration a class names has no provider: {declaration:?}"
                        ))
                    }
                }
            }
        }
        // So does a construction of one, whose box the unit's entry for the constructor builds.
        if constructor
            && selected.class_contract().is_some_and(|class| {
                class.has_unit_box()
                    || (state.capabilities.target_boxes_arrays_by_overrides
                        && class.is_array_value_class())
            })
        {
            walk_value_class_overrides(
                platform,
                bodies,
                selected,
                &mut state,
                ArrayEdges::IfFrozen,
            )?;
        }
        let primitive = facts
            .common_primitive(&identity, bodies)
            .map_err(|reason| format!("an invalid common primitive declaration: {reason:?}"))?;
        let target = facts
            .target_intrinsic(&identity, bodies, capabilities.target_realizes_intrinsic)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?;
        let callable = facts
            .target_callable(&identity, bodies, capabilities.target_realizes_callable)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?;
        // Body lowering realizes a read of `coroutineContext` as the context intrinsic, so the
        // getter's own body (it throws) is neither emitted nor a dependency.
        let coroutine_context = facts
            .coroutine_context(&identity)
            .map_err(|reason| format!("an invalid coroutine context declaration: {reason:?}"))?;
        let getter = !externals.contains_key(&identity)
            && primitive.is_none()
            && target.is_none()
            && !callable
            && intrinsics.get(&identity).is_none()
            && facts
                .target_getter(&identity, bodies, capabilities.target_realizes_getter)
                .map_err(|reason| format!("an invalid target getter declaration: {reason:?}"))?;
        let member = facts
            .target_member(&identity, capabilities.target_represents_classifier)
            .map_err(|reason| format!("an invalid target member declaration: {reason:?}"))?;
        // A member of a class the target lays out, or of one no support unit materializes, is a
        // leaf: support bodies call it through its declaration, as source calls do, and the
        // target realizes it. Every target realizes one of `kotlin.Any`'s members, or a
        // declaration overriding one, from the receiver's own representation, as it does for a
        // source call. A target which realizes no other declaration outside its emitted bodies
        // has no other such leaf: body lowering declines a call of one, as it declines any
        // unmodelled form.
        let emitted_default = state.emitted_defaults.contains(&identity);
        // A default an object emits is also the declaration its callers dispatch through, so it
        // keeps the edge a call of it needs.
        let object_default = state.object_defaults.contains(&identity);
        let dispatches_default_accessor =
            dispatches_interface_accessor(&realization) && bodies.is_interface_default(&identity);
        let outside_edge = if member
            || ((!emitted_default || object_default)
                && is_outside_units(platform, bodies, &facts, selected)?)
        {
            Some(member_edge(&facts, selected)?)
        } else {
            None
        };
        let external_member = outside_edge.as_ref().is_some_and(|edge| {
            capabilities.target_realizes_bodyless || edge.realizes_any_member()
        });
        // A call of a member realized outside the unit carries the facts the member hierarchy
        // decorates a source call of it with; the edge is what authorizes the call.
        if let Some(edge) = outside_edge.filter(|_| external_member) {
            authorized_member_edges.insert(identity.clone(), edge);
        }
        if dispatches_default_accessor {
            authorized_member_edges.entry(identity.clone()).or_default();
        }
        // A final member of a class the target lays out is emitted from its body as a function of
        // its receiver; the target realizes only what has no body of its own to emit.
        let represented_final_member = facts
            .left_member(&identity, capabilities.target_represents_classifier)
            || (member
                && selected.class_contract().is_some_and(|class| {
                    crate::klib_lowering::emits_represented_final_member(selected, class, bodies)
                }));
        let emits_body = !externals.contains_key(&identity)
            && (!member || represented_final_member)
            && (!external_member || object_default || represented_final_member)
            // A virtual accessor reaches the declaration, and class dispatch reaches any
            // inherited default body. A root or a released default emits that body.
            && (emitted_default || !dispatches_default_accessor)
            && !constructor
            && (dispatched_member || primitive.is_none())
            && target.is_none()
            && !callable
            && !getter
            && !coroutine_context
            && intrinsics.get(&identity).is_none()
            && bodies.function_has_body(&identity) == Some(true);
        if requires_ordinary
            && emits_body
            && (!matches!(
                realization.kind,
                ExternalCallableKind::TopLevel
                    | ExternalCallableKind::Extension
                    | ExternalCallableKind::Member
            ) || !realization
                .klib_body_declaration_modifiers
                .is_some_and(|modifiers| {
                    modifiers.permits_ordinary_body() || modifiers.permits_expanded_body()
                }))
        {
            return Err(format!("a transitive KLIB body has no supported ordinary declaration contract: {identity:?}"));
        }
        // A member of an ordinary class is called on an instance one of the constructors that
        // initialize the class created, which materializes the class. A call of a member no
        // program instance can receive, such as one read after a type test of a class nothing
        // constructs, still names the class, so its materialization is as much a dependency as
        // the member's own body.
        if let Some(class) = selected.class_contract().filter(|class| {
            !class.is_value
                && !class.declares_instances()
                && selected.kind() == ExternalCallableKind::Member
                && !represented_final_member
                && (emits_body || !member)
        }) {
            state.pending.extend(
                ordinary_class_constructors(platform, bodies, &facts, class)?
                    .into_iter()
                    .map(|constructor| (constructor, None)),
            );
        }
        if emits_body {
            // A member of a value class materializes the class, whose boxed instances dispatch to
            // its overrides.
            if selected.class_contract().is_some_and(|class| {
                class.has_unit_box()
                    || (state.capabilities.target_boxes_arrays_by_overrides
                        && class.is_array_value_class())
            }) && selected.kind() == ExternalCallableKind::Member
            {
                walk_value_class_overrides(
                    platform,
                    bodies,
                    selected,
                    &mut state,
                    ArrayEdges::IfFrozen,
                )?;
            }
            // A member of an object reads the instance the object's own initialization created,
            // which materializes the object once with every member dispatch reaches. So does a
            // body reading an object's value, unless the target represents that object itself.
            if let Some(class) = member_object(platform, &identity) {
                walk_declared_instances(platform, bodies, &facts, class, &mut state)?;
            }
            let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
            // A local class's superclass delegation links its constructor in the delegation role,
            // which the closure decides as the unit's linker does.
            for delegation in &emitted.superclass_delegations {
                facts
                    .check_superclass_delegation(delegation, bodies)
                    .map_err(|reason| format!("an invalid superclass delegation: {reason:?}"))?;
            }
            read_values(
                platform,
                bodies,
                &facts,
                &identity.module,
                &emitted.objects,
                &mut state,
            )?;
            // A `super` call runs the interface body it names without dispatch, so the unit
            // emits that body as a callable entry even where no class inherits it.
            for target in emitted
                .super_callables
                .iter()
                .filter(|target| bodies.is_interface_default(target))
            {
                if state.object_defaults.insert(target.clone()) {
                    state.emitted_defaults.insert(target.clone());
                    visited.remove(target);
                    state.pending.push_back((target.clone(), None));
                }
            }
            hold_local_class_defaults(&mut state, &emitted.inherited_defaults);
            // A call of a suspend inline function expands the copy its library prepared, so the
            // callables that copy names are reached with it.
            state.pending.extend(
                bodies
                    .expansion_copy_callables(
                        expansion_copies,
                        &identity,
                        crate::klib_lowering::EMITTED_CALL_FORMS,
                    )
                    .into_iter()
                    .map(|callee| (callee, None)),
            );
            // A default member of an interface calls the private members of its interface as a
            // member of a materialized class calls those of its class.
            let member_class = selected
                .class_contract()
                .filter(|class| class.emits_members() || class.emits_default_members())
                .cloned();
            state.pending.extend(
                emitted
                    .callables
                    .iter()
                    .cloned()
                    .map(|callee| (callee, member_class.clone())),
            );
        }
        // An abstract member a materialized class dispatches to is a slot without a body, but its
        // parameter defaults are emitted with the class, for the entry a call leaving them out
        // goes through: the callables they call are reached as a body's are.
        else if let (Some(class), true) = (
            member_class.as_ref().filter(|class| class.emits_members()),
            selected.kind() == ExternalCallableKind::Member
                && bodies.function_has_body(&identity) == Some(false),
        ) {
            let emitted = crate::klib_lowering::emitted_body(bodies, &identity)?;
            state.pending.extend(
                emitted
                    .callables
                    .iter()
                    .cloned()
                    .map(|callee| (callee, Some(class.clone()))),
            );
        }
        // A call of an abstract member of an ordinary class dispatches through the class's table,
        // which the unit numbers once it materializes the class, though the program constructs
        // none of its subclasses: the class's own constructors root it, as a member with a body
        // does.
        if !emits_body
            && selected.kind() == ExternalCallableKind::Member
            && bodies.function(&identity).is_some_and(|(_, function)| {
                crate::metadata::semantic::declaration_modality(function.base.flags)
                    == crate::metadata::semantic::KotlinModality::Abstract
            })
        {
            if let Some(class) = selected.class_contract().filter(|class| {
                class.kind == crate::libraries::TypeKind::Class
                    && !class.is_value
                    && class.emits_members()
            }) {
                state.pending.extend(
                    ordinary_class_constructors(platform, bodies, &facts, class)?
                        .into_iter()
                        .map(|constructor| (constructor, None)),
                );
            }
        }
        if !state
            .declarations
            .iter()
            .any(|(target, _)| *target == declaration_target)
        {
            state.declarations.push((declaration_target, realization));
        }
    }
    Ok(FrozenClosure {
        declarations: state.declarations,
        js_externals,
        authorized_member_edges,
        indices_bounds,
        read_classes: state.read_classes,
        dispatched: state.dispatched.into_iter().collect(),
        private_member_classes: state.private_member_classes,
        object_defaults: state.object_defaults.into_iter().collect(),
    })
}

pub(super) struct OrdinaryRootCapabilities<'a> {
    pub(super) realizes_intrinsic: &'a dyn Fn(crate::libraries::CompilerIntrinsic) -> bool,
    pub(super) realizes_callable:
        &'a dyn Fn(crate::libraries::DependencyCallableSignature<'_>) -> bool,
    pub(super) realizes_getter: &'a dyn Fn(crate::backend::DependencyGetterSignature<'_>) -> bool,
    pub(super) represents_classifier: &'a dyn Fn(crate::types::TypeName) -> bool,
    pub(super) retains_initializer: &'a dyn Fn(KlibBodyCallable<'_>) -> Result<bool, &'static str>,
}

/// What the closure accumulates while it walks the producer graph.
struct ClosureState<'c, 'u> {
    /// Each callee, with the materialized class whose member's body calls it.
    pending: VecDeque<(
        KlibDependencyCallable,
        Option<crate::libraries::KlibBodyClassContract>,
    )>,
    declarations: Vec<(crate::fir::ExternalCallableId, ExternalCallableRealization)>,
    /// Declaration-only evidence already pushed, which the closure never walks.
    declared: HashSet<KlibDependencyCallable>,
    /// The objects whose initialization the closure already walks.
    objects: HashSet<crate::types::TypeName>,
    /// The library objects whose values the walked bodies read, which the unit materializes.
    read_classes: Vec<crate::libraries::KlibBodyClassContract>,
    /// Members of a materialized class that dispatch reaches: their bodies are emitted even where
    /// a call of one folds to a common operation, as a virtual call runs the body.
    dispatched: HashSet<KlibDependencyCallable>,
    /// The classes declaring a private member a class nested in them calls.
    private_member_classes: Vec<crate::libraries::KlibBodyClassContract>,
    /// Interface default bodies a class of the file inherits, emitted for its dispatch record
    /// though no support unit materializes the interface.
    emitted_defaults: HashSet<KlibDependencyCallable>,
    /// Interface defaults a materialized object, constructed class or local class inherits, each
    /// with the class that emits it (none for a local class), not yet released: a default is
    /// dispatched to only once a walked body or the emitted source calls a declaration it
    /// implements, so reaching it earlier would walk a body nothing can run.
    inherited_defaults: Vec<(
        crate::klib_lowering::InheritedDefault,
        Option<crate::libraries::KlibBodyClassContract>,
    )>,
    /// The inherited defaults released, whose bodies their object emits.
    object_defaults: HashSet<KlibDependencyCallable>,
    /// The dependency members the emitted source calls through dispatch.
    dispatched_calls: &'c HashSet<KlibDependencyCallable>,
    capabilities: &'c super::DependencyLeafCapabilities<'u>,
}

impl ClosureState<'_, '_> {
    /// Queue bodies reached through the materialized class's dispatch table. An inherited body
    /// need not be called by the class's initialization or by any of its own methods.
    fn enqueue_dispatched(
        &mut self,
        members: Vec<KlibDependencyCallable>,
        class: Option<&crate::libraries::KlibBodyClassContract>,
    ) {
        self.pending.extend(
            members
                .iter()
                .map(|member| (member.clone(), class.cloned())),
        );
        self.dispatched.extend(members);
    }
}

/// Record the library objects `objects` a walked body or initialization reads as values, and walk
/// each one's initialization. An object the target represents itself, or one an earlier unit
/// materialized and exports the instance of, is read as it is and needs no walk.
fn read_values(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    facts: &crate::klib_lowering::KlibCalleeFacts<'_>,
    module: &str,
    objects: &[crate::metadata::id_signature::KlibPublicIdSignature],
    state: &mut ClosureState<'_, '_>,
) -> Result<(), String> {
    for (signature, classifier) in objects.iter().filter_map(|signature| {
        Some((
            signature,
            crate::klib_lowering::object_classifier(signature)?,
        ))
    }) {
        if (state.capabilities.target_represents_classifier)(classifier)
            || state.capabilities.unit.reads_realized(classifier)
        {
            continue;
        }
        // A library publishes the classes its metadata declares; an object only its serialized IR
        // declares (one a compiler plugin added) is read from that declaration.
        let contract = if platform.publishes_klib_class(classifier) {
            platform.klib_body_class_contract(classifier)
        } else {
            crate::klib_lowering::serialized_class_contract(bodies, module, signature, classifier)
        };
        let Some(class) =
            contract.filter(|class| class.declares_instances() && class.emits_members())
        else {
            continue;
        };
        read_class(platform, bodies, facts, class, state)?;
    }
    Ok(())
}

/// Record that a walked body reads an instance of `class`, an object or an enum class, and walk
/// its initialization. A class whose initialization no unit admits is realized where its own
/// module exports its instances, as a call of its member is.
fn read_class(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    facts: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: crate::libraries::KlibBodyClassContract,
    state: &mut ClosureState<'_, '_>,
) -> Result<(), String> {
    if declared_instances_initialization(platform, bodies, facts, &class)?.is_none() {
        return Ok(());
    }
    if !state
        .read_classes
        .iter()
        .any(|read| read.classifier == class.classifier)
    {
        state.read_classes.push(class.clone());
    }
    walk_declared_instances(platform, bodies, facts, class, state)
}

/// The class contract of the class that declares the synthetic accessor `identity`.
fn synthetic_accessor_owner(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Option<crate::libraries::KlibBodyClassContract> {
    platform.klib_body_class_contract(declaring_class(bodies, identity)?.classifier)
}

/// The serialized class that declares a member, with the public signature it is serialized under
/// and the classifier that signature names. A class without a public signature (a local class, or
/// one private to its file) is not a declaring class.
struct DeclaringClass<'b> {
    class: &'b crate::metadata::klib_ir::tree::KlibIrClass,
    signature: &'b crate::metadata::id_signature::KlibPublicIdSignature,
    classifier: crate::types::TypeName,
}

/// The serialized class that declares the member `identity`.
fn declaring_class<'b>(
    bodies: &'b KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Option<DeclaringClass<'b>> {
    let crate::klib_libraries::LocatedMember::One { class, .. } = bodies.member_owner(identity)
    else {
        return None;
    };
    let crate::metadata::klib_ir::KlibIrSignature::Public(signature) = &class.base.symbol.signature
    else {
        return None;
    };
    Some(DeclaringClass {
        class,
        signature,
        classifier: crate::klib_lowering::object_classifier(signature)?,
    })
}

/// The contract of the class declaring `identity`, an internal member or a member of an internal
/// class that its library's metadata does not publish, which any body of the library calls, from a
/// top-level function as well as from a class.
fn unpublished_member_class(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Option<crate::libraries::KlibBodyClassContract> {
    if is_private_member(bodies, identity) {
        return None;
    }
    unpublished_class_contract(
        platform,
        bodies,
        identity,
        declaring_class(bodies, identity)?,
    )
}

/// Whether `identity` is a member its library's metadata does not publish.
fn is_unpublished_declaration(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> bool {
    declaring_class(bodies, identity)
        .zip(bodies.function(identity))
        .is_some_and(|(declaring, (_, function))| {
            crate::klib_lowering::is_unpublished_member(
                function.base.flags,
                declaring.class.base.flags,
            )
        })
}

/// Whether the serialized member `identity` is declared private, so only its class calls it.
fn is_private_member(bodies: &KlibDeclarationBodies, identity: &KlibDependencyCallable) -> bool {
    bodies.function(identity).is_some_and(|(_, function)| {
        crate::metadata::semantic::declaration_visibility(function.base.flags)
            == crate::types::Visibility::Private
    })
}

/// The authenticated contract of `declaring` when `identity` is a direct member of it that no
/// provider records.
fn unpublished_class_contract(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    declaring: DeclaringClass<'_>,
) -> Option<crate::libraries::KlibBodyClassContract> {
    // A class the library's metadata publishes is declared by it, which a provider records; a
    // class a compiler plugin added to the library's IR is published by no provider and is
    // declared by its serialized declaration alone.
    let contract = if !platform.publishes_klib_class(declaring.classifier) {
        crate::klib_lowering::serialized_class_contract(
            bodies,
            &identity.module,
            declaring.signature,
            declaring.classifier,
        )
    } else {
        platform.klib_body_class_contract(declaring.classifier)
    };
    contract.filter(|class| crate::klib_lowering::is_private_class_member(bodies, identity, class))
}

/// The materialized class declaring `identity`, a private member called from a member of `caller`.
/// Kotlin makes a private member visible anywhere inside its declaring class, and a private member
/// of a companion object anywhere inside the class containing that companion, so the caller may be
/// the declaring class, a class nested in it, or the class whose companion declares the member.
fn private_member_class(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    caller: crate::libraries::KlibBodyClassContract,
) -> Option<crate::libraries::KlibBodyClassContract> {
    if crate::klib_lowering::is_private_class_member(bodies, identity, &caller) {
        return Some(caller);
    }
    let declaring = declaring_class(bodies, identity)?;
    // An internal member, or a member of an internal class, is called by any body of its library,
    // not only inside its declaring class.
    if !is_private_member(bodies, identity) {
        return unpublished_class_contract(platform, bodies, identity, declaring);
    }
    let scope = if crate::metadata::semantic::class_is_companion(declaring.class.base.flags) {
        declaring.classifier.nested_owner()?
    } else {
        declaring.classifier
    };
    let declaring = declaring.classifier;
    std::iter::successors(Some(caller.classifier), |class| class.nested_owner())
        .any(|class| class == scope)
        .then(|| platform.klib_body_class_contract(declaring))
        .flatten()
        .filter(|class| crate::klib_lowering::is_private_class_member(bodies, identity, class))
}

/// The next callee to walk. When none is pending, the inherited interface defaults a walked body
/// now reaches through a declaration they implement are released: each is emitted with its
/// object, as a member dispatch reaches.
fn next_pending(
    state: &mut ClosureState<'_, '_>,
    visited: &mut HashSet<KlibDependencyCallable>,
) -> Option<(
    KlibDependencyCallable,
    Option<crate::libraries::KlibBodyClassContract>,
)> {
    loop {
        if let Some(next) = state.pending.pop_front() {
            return Some(next);
        }
        let (released, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut state.inherited_defaults)
            .into_iter()
            .partition(|(default, _)| {
                // A call of the default's own declaration reaches it as well: `implemented` lists
                // the declarations it overrides, and an instance whose class inherits it answers
                // a call named by the declaring interface from its record.
                std::iter::once(&default.body)
                    .chain(&default.implemented)
                    .any(|callee| {
                        visited.contains(callee) || state.dispatched_calls.contains(callee)
                    })
            });
        state.inherited_defaults = waiting;
        if released.is_empty() {
            return None;
        }
        for (default, class) in released {
            // The call that released it may have reached the default first, as a declaration
            // only: it is walked again, now as a body its object emits.
            visited.remove(&default.body);
            state.emitted_defaults.insert(default.body.clone());
            state.object_defaults.insert(default.body.clone());
            state.dispatched.insert(default.body.clone());
            state.pending.push_back((default.body, class));
        }
    }
}

/// Hold the interface defaults the local classes of a walked body inherit until a walked body
/// calls a declaration one implements, as an object's are held. A default already held or
/// released is held once: a default constructing a class that inherits it reaches itself.
fn hold_local_class_defaults(
    state: &mut ClosureState<'_, '_>,
    defaults: &[(KlibDependencyCallable, Vec<KlibDependencyCallable>)],
) {
    for (body, implemented) in defaults.iter().cloned() {
        hold_inherited_default(
            state,
            crate::klib_lowering::InheritedDefault { body, implemented },
            None,
        );
    }
}

/// Hold `default`, emitted with `class`, until a walked body calls a declaration it implements.
/// A default already held or released is held once.
fn hold_inherited_default(
    state: &mut ClosureState<'_, '_>,
    default: crate::klib_lowering::InheritedDefault,
    class: Option<crate::libraries::KlibBodyClassContract>,
) {
    if state.object_defaults.contains(&default.body)
        || state
            .inherited_defaults
            .iter()
            .any(|(held, _)| held.body == default.body)
    {
        return;
    }
    state.inherited_defaults.push((default, class));
}

fn walk_declared_instances(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    facts: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: crate::libraries::KlibBodyClassContract,
    walk: &mut ClosureState<'_, '_>,
) -> Result<(), String> {
    if !walk.objects.insert(class.classifier) {
        return Ok(());
    }
    if let Some(initialization) = struct_companion_initialization(&class) {
        walk.pending.extend(
            initialization
                .callees
                .into_iter()
                .map(|callee| (callee, Some(class.clone()))),
        );
        return Ok(());
    }
    // The class is admitted against its superclass's constructor declaration, which the walk's own
    // facts do not select; every fact read of the admitted class below shares that admission.
    let superclasses = object_superclasses(platform, bodies, &class);
    let facts = &with_realized_declarations(facts.clone(), &superclasses);
    let Some(initialization) = admitted_initialization(bodies, facts, &class)? else {
        return Ok(());
    };
    walk.pending.extend(
        initialization
            .callees
            .into_iter()
            .map(|callee| (callee, Some(class.clone()))),
    );
    let dispatched = facts
        .declared_instances_dispatched_members(&class, bodies)
        .map_err(|reason| format!("an invalid object member: {reason:?}"))?;
    walk.enqueue_dispatched(dispatched, Some(&class));
    walk.inherited_defaults.extend(
        facts
            .object_inherited_defaults(&class, bodies)
            .map_err(|reason| format!("an invalid object member: {reason:?}"))?
            .into_iter()
            .map(|default| (default, Some(class.clone()))),
    );
    for overridden in facts
        .declared_instances_overridden_declarations(&class, bodies)
        .map_err(|reason| format!("an invalid object override: {reason:?}"))?
    {
        if walk.declared.insert(overridden.clone()) {
            walk.declarations.push(
                platform
                    .external_callable_by_dependency(&overridden)
                    .ok_or_else(|| {
                        format!("an overridden KLIB declaration has no provider: {overridden:?}")
                    })?,
            );
        }
    }
    // The objects the initialization reads are materialized with this one.
    read_values(
        platform,
        bodies,
        facts,
        &class.module,
        &initialization.objects,
        walk,
    )
}

/// The library objects the emitted source reads as values, which a support unit materializes:
/// every object a KLIB serializes whose representation the target does not own and whose
/// initialization a unit admits, as for an object whose member the source calls. Any other object
/// is realized where its own module exports its instance.
pub(super) fn ordinary_root_objects(
    platform: &dyn SemanticPlatform,
    source: &CheckedIrFile<'_>,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    target_represents_classifier: &dyn Fn(crate::types::TypeName) -> bool,
) -> Result<Vec<crate::libraries::KlibBodyClassContract>, String> {
    let mut objects: Vec<crate::libraries::KlibBodyClassContract> = Vec::new();
    for expression in crate::ir::emitted_body_roots(&source.ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(&source.ir, root))
    {
        let Some(classifier) = crate::ir::instances_read(&source.ir, expression) else {
            continue;
        };
        if source.ir.class_id_by_name(classifier).is_some()
            || target_represents_classifier(classifier)
            || objects.iter().any(|object| object.classifier == classifier)
        {
            continue;
        }
        let Some(class) = platform
            .klib_body_class_contract(classifier)
            .filter(|class| class.declares_instances() && class.emits_members())
        else {
            continue;
        };
        if declared_instances_initialization(platform, bodies, callees, &class)?.is_some() {
            objects.push(class);
        }
    }
    Ok(objects)
}

/// The dependency members `source` calls on an instance, whichever body dispatch then runs: a
/// call of one reaches the interface defaults implementing it that a materialized class inherits.
pub(super) fn dispatched_source_calls(
    source: &CheckedIrFile<'_>,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let mut calls = Vec::new();
    for (expression, target, construction) in emitted_file_targets(source)? {
        if construction {
            continue;
        }
        let Some(selected) = source.callables.klib_body_callable_at(expression, target) else {
            continue;
        };
        if selected.kind() == ExternalCallableKind::Member {
            calls.push(selected.identity().clone());
        }
    }
    Ok(calls)
}

pub(super) fn ordinary_roots<'a>(
    platform: &dyn SemanticPlatform,
    source: &'a CheckedIrFile<'_>,
    bodies: &KlibDeclarationBodies,
    intrinsics: &KlibIntrinsicFacts,
    callees: &crate::klib_lowering::KlibCalleeFacts<'a>,
    capabilities: &OrdinaryRootCapabilities<'_>,
) -> Result<Vec<KlibBodyCallable<'a>>, String> {
    let target_realizes_intrinsic = capabilities.realizes_intrinsic;
    let target_represents_classifier = capabilities.represents_classifier;
    let mut roots = Vec::new();
    let mut seen = HashSet::default();
    for (expression, target, construction) in emitted_file_targets(source)? {
        let callable = source
            .callables
            .callable(target)
            .ok_or("an emitted dependency callable has no frozen fact")?;
        let Some(selected) = source.callables.klib_body_callable_at(expression, target) else {
            continue;
        };
        if construction != (callable.kind == ExternalCallableKind::Constructor) {
            return Err(
                "an emitted dependency construction disagrees with its selected callable role"
                    .to_owned(),
            );
        }
        if construction {
            // A target can already provide a constructor whose KLIB publishes metadata only.
            // Only an executable serialized declaration asks this phase to realize its body.
            if bodies.function_has_body(selected.identity()) != Some(true) {
                continue;
            }
            // A value class's box is materialized by the construction itself. Otherwise the
            // constructor's delegation chain is admitted with the declarations it reaches, as the
            // closure admits it.
            let superclasses = superclass_realizations(platform, bodies, selected.identity());
            if (selected
                .class_contract()
                .is_some_and(crate::libraries::KlibBodyClassContract::has_unit_box)
                || with_realized_declarations(callees.clone(), &superclasses)
                    .constructor_initialization_callees(selected.identity(), bodies)
                    .map_err(|reason| format!("an invalid constructor root: {reason:?}"))?
                    .is_some())
                && seen.insert(selected.identity())
            {
                roots.push(selected);
            }
            continue;
        }
        // Virtual instance dispatch is a different emission capability. This category accepts
        // declaration-owned top-level and extension frames, and the members of a class the unit
        // materializes, which dispatch statically.
        if !callable.is_top_level()
            && !is_materialized_class_member(platform, bodies, callees, selected)?
        {
            continue;
        }
        // A source call of an overridable member of an open or abstract class dispatches on an
        // instance of any subclass. A final member has the one body, but its instance may still be
        // one the target lays out itself (an array's `IntIterator`), which only a class the target
        // represents has; every instance of any other class is built by a constructor of the
        // program.
        let represented_final = callees.leaves_member(selected)
            || selected.class_contract().is_some_and(|class| {
                crate::klib_lowering::emits_represented_final_member(selected, class, bodies)
            });
        if !callable.is_top_level()
            && !represented_final
            && selected.class_contract().is_some_and(|class| {
                !class.is_value
                    && class.modality != crate::metadata::semantic::KotlinModality::Final
                    && (target_represents_classifier(class.classifier)
                        || callable
                            .klib_body_declaration_modifiers
                            .is_none_or(|modifiers| modifiers.is_overridable()))
            })
        {
            continue;
        }
        // A member of a classifier the target represents itself is the target's to realize, unless
        // it is a final one whose body the unit emits as a function of its receiver.
        if !represented_final
            && callees
                .target_member(selected.identity(), target_represents_classifier)
                .map_err(|reason| format!("an invalid target member declaration: {reason:?}"))?
        {
            continue;
        }
        if callees
            .target_intrinsic(selected.identity(), bodies, target_realizes_intrinsic)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?
            .is_some()
        {
            continue;
        }
        if callees
            .target_callable(selected.identity(), bodies, capabilities.realizes_callable)
            .map_err(|reason| format!("an invalid target declaration: {reason:?}"))?
        {
            continue;
        }
        // A getter the target answers itself (an array's `storage`) is realized at each read,
        // as the closure leaves it, never lowered from its body.
        if callees
            .target_getter(selected.identity(), bodies, capabilities.realizes_getter)
            .map_err(|reason| format!("an invalid target getter declaration: {reason:?}"))?
        {
            continue;
        }
        let Some(modifiers) = callable.klib_body_declaration_modifiers else {
            continue;
        };
        if !modifiers.permits_ordinary_body()
            || intrinsics.get(selected.identity()).is_some()
            || bodies.function_has_body(selected.identity()) != Some(true)
        {
            continue;
        }
        // The complete selected/raw header is authenticated by transactional unit lowering.
        // A malformed known ordinary body is an obligation, not a failed eligibility probe.
        if seen.insert(selected.identity()) {
            roots.push(selected);
        }
    }
    // A class of this file extending a dependency class initializes each instance with the
    // dependency constructor it delegates to, so that constructor materializes its class just as
    // a construction does.
    let mut delegations = source
        .ir
        .external_super_constructors
        .values()
        .chain(source.ir.external_secondary_super_constructors.values())
        .map(|target| target.declaration)
        .collect::<Vec<_>>();
    let mut distinct = std::collections::HashSet::new();
    delegations.retain(|&target| distinct.insert(target));
    delegations.sort_by_cached_key(|&target| source.callables.declaration_order_of(target));
    for target in delegations {
        let Some(selected) = source
            .callables
            .callable(target)
            .ok_or("a dependency superclass constructor has no frozen fact")?
            .klib_body_callable()
        else {
            continue;
        };
        if (capabilities.retains_initializer)(selected)? {
            if !callees
                .authenticates_retained_constructor(selected.identity(), bodies)
                .map_err(|reason| {
                    format!("an invalid retained superclass initializer: {reason:?}")
                })?
            {
                return Err("a retained superclass initializer without its authenticated constructor header".into());
            }
            continue;
        }
        if bodies.function_has_body(selected.identity()) != Some(true) {
            continue;
        }
        // The constructor's delegation chain is admitted with the declarations it reaches, as the
        // closure admits it.
        let chain = superclass_realizations(platform, bodies, selected.identity());
        if with_realized_declarations(callees.clone(), &chain)
            .constructor_initialization_callees(selected.identity(), bodies)
            .map_err(|reason| format!("an invalid superclass constructor root: {reason:?}"))?
            .is_some()
            && seen.insert(selected.identity())
        {
            roots.push(selected);
        }
    }
    // A class of this file inherits a dependency interface's default and does not override it, so
    // its dispatch record calls that default's body. The body is an emitted use of the class, not
    // of an expression, and dispatches statically from the record.
    let mut defaults = emitted_inherited_default_targets(&source.ir)
        .chain(emitted_super_default_targets(&source.ir))
        .collect::<Vec<_>>();
    let mut distinct = std::collections::HashSet::new();
    defaults.retain(|&target| distinct.insert(target));
    defaults.sort_by_cached_key(|&target| source.callables.declaration_order_of(target));
    for target in defaults {
        let frozen = source
            .callables
            .callable(target)
            .ok_or("an inherited dependency default has no frozen fact")?;
        // Only an interface default runs from a library body through a `super` call; a class
        // member (`kotlin.Any`, `kotlin.Throwable`) is realized by the target.
        if !frozen.owner_is_interface {
            continue;
        }
        let Some(selected) = frozen.klib_body_callable() else {
            continue;
        };
        if intrinsics.get(selected.identity()).is_none()
            && bodies.function_has_body(selected.identity()) == Some(true)
            && seen.insert(selected.identity())
        {
            roots.push(selected);
        }
    }
    Ok(roots)
}

/// Whether `callable` is a member of a class which a support unit materializes and emits the
/// member as a member of. A value class is materialized by its members; an ordinary class only by
/// the admitted initialization of its primary constructor, the same plan lowering executes. A
/// builtin type of the common type model is neither.
fn is_materialized_class_member(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    callable: KlibBodyCallable<'_>,
) -> Result<bool, String> {
    if callable.kind() != ExternalCallableKind::Member {
        return Ok(false);
    }
    if crate::klib_lowering::is_receiver_member(callable, bodies, callees) {
        // Every target realizes one of `kotlin.Any`'s members from the receiver's own
        // representation, a builtin value included, so such a member stays the target's.
        return Ok(!member_edge(callees, callable)?.realizes_any_member());
    }
    let Some(class) = callable
        .class_contract()
        .filter(|class| class.emits_members())
    else {
        return Ok(false);
    };
    if class.is_value {
        return Ok(true);
    }
    if class.declares_instances() {
        return Ok(declared_instances_initialization(platform, bodies, callees, class)?.is_some());
    }
    Ok(!ordinary_class_constructors(platform, bodies, callees, class)?.is_empty())
}

/// The initialization edges of the object `class`, when its admitted initialization materializes
/// it. The object's own members carry its class, and only its declaration creates its instance
/// through its exact primary constructor.
fn declared_instances_initialization(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: &crate::libraries::KlibBodyClassContract,
) -> Result<Option<DeclaredInstancesInitialization>, String> {
    callees
        .object_initializations()
        .get_or_derive(class.classifier, callees, |frozen| {
            if let Some(initialization) = struct_companion_initialization(class) {
                return Ok(Some(initialization));
            }
            let superclasses = object_superclasses(platform, bodies, class);
            let facts = with_realized_declarations(frozen.clone(), &superclasses);
            admitted_initialization(bodies, &facts, class)
        })
}

/// The initialization of an interop struct's generated companion: the `CStructVar.Type`
/// constructor it delegates to with its size and alignment, which the unit builder synthesizes the
/// object around, as Kotlin/Native does at link time.
fn struct_companion_initialization(
    class: &crate::libraries::KlibBodyClassContract,
) -> Option<DeclaredInstancesInitialization> {
    let struct_type = class.struct_type.as_ref()?;
    Some(DeclaredInstancesInitialization {
        callees: vec![struct_type.super_constructor.clone()],
        objects: Vec::new(),
    })
}

/// The declarations of the superclass constructors the object `class` delegates to, which its
/// admission needs selected. Empty for a class without a primary constructor.
fn object_superclasses(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    class: &crate::libraries::KlibBodyClassContract,
) -> Vec<crate::libraries::ExternalCallableRealization> {
    let Some(primary) = class.primary_constructor.clone() else {
        return Vec::new();
    };
    superclass_realizations(
        platform,
        bodies,
        &KlibDependencyCallable {
            module: class.module.clone(),
            declaration: crate::libraries::KlibDeclarationSignature::Public(primary),
        },
    )
}

/// [`declared_instances_initialization`] over facts that already select the superclass
/// declarations of `class`.
fn admitted_initialization(
    bodies: &KlibDeclarationBodies,
    facts: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: &crate::libraries::KlibBodyClassContract,
) -> Result<Option<DeclaredInstancesInitialization>, String> {
    if class.primary_constructor.is_none() {
        return Ok(None);
    }
    let Some(callees) = facts
        .declared_instances_callees(class, bodies)
        .map_err(|reason| format!("an invalid object initialization: {reason:?}"))?
    else {
        return Ok(None);
    };
    let objects = facts
        .declared_instances_objects(class, bodies)
        .map_err(|reason| format!("an invalid object initialization: {reason:?}"))?;
    Ok(Some(DeclaredInstancesInitialization { callees, objects }))
}

/// The initialization edges of each object the closed bodies read, which the unit materializes
/// with every member dispatch reaches, as it materializes the object of a member it calls.
pub(super) fn read_class_initializations(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let mut edges = Vec::new();
    for class in callees.read_classes() {
        if let Some(initialization) =
            declared_instances_initialization(platform, bodies, callees, class)?
        {
            edges.extend(initialization.callees);
        }
    }
    Ok(edges)
}

/// The enum class whose implicit `values`, `valueOf` or `entries` getter `selected` is.
fn implicit_enum_member_class(
    platform: &dyn SemanticPlatform,
    selected: KlibBodyCallable<'_>,
) -> Option<crate::libraries::KlibBodyClassContract> {
    selected.implicit_enum_instance_class(platform)
}

/// The object declaring the member `identity`, when a support unit materializes it.
pub(super) fn member_object(
    platform: &dyn SemanticPlatform,
    identity: &KlibDependencyCallable,
) -> Option<crate::libraries::KlibBodyClassContract> {
    let (_, realization) = platform.external_callable_by_dependency(identity)?;
    let selected = realization.klib_body_callable()?;
    selected
        .class_contract()
        .filter(|class| {
            class.declares_instances()
                && class.emits_members()
                && selected.kind() == ExternalCallableKind::Member
        })
        .cloned()
}

/// The initialization edges of the object declaring the member `identity`, when a support unit
/// materializes the object, which every call of the member reads its instance from.
pub(super) fn member_object_initialization(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    identity: &KlibDependencyCallable,
) -> Result<Option<Vec<KlibDependencyCallable>>, String> {
    match member_object(platform, identity) {
        Some(class) => Ok(
            declared_instances_initialization(platform, bodies, callees, &class)?
                .map(|initialization| initialization.callees),
        ),
        None => Ok(None),
    }
}

/// The initialization edges of the library objects the body or initialization of `identity`
/// reads as values, which the unit materializes with every member dispatch reaches on them.
pub(super) fn read_object_initializations(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    identity: &KlibDependencyCallable,
    constructor: bool,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let objects = if constructor {
        callees
            .constructor_initialization_objects(identity, bodies)
            .map_err(|reason| format!("an invalid class initialization: {reason:?}"))?
    } else {
        bodies.emitted_body_objects(identity, crate::klib_lowering::EMITTED_CALL_FORMS)?
    };
    let mut edges = Vec::new();
    for class in objects
        .iter()
        .filter_map(crate::klib_lowering::object_classifier)
        .filter_map(|classifier| callees.read_class(classifier))
    {
        if let Some(initialization) =
            declared_instances_initialization(platform, bodies, callees, class)?
        {
            edges.extend(initialization.callees);
        }
    }
    Ok(edges)
}

/// The constructors that initialize the ordinary class `class`, when each one's admitted
/// initialization materializes the class: its primary constructor, or each constructor of a class
/// without one. Empty when the class is not materialized.
fn ordinary_class_constructors(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: &crate::libraries::KlibBodyClassContract,
) -> Result<Vec<KlibDependencyCallable>, String> {
    callees
        .class_materializations()
        .get_or_derive(class.classifier, callees, |frozen| {
            derive_ordinary_class_constructors(platform, bodies, frozen, class)
        })
}

fn derive_ordinary_class_constructors(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    class: &crate::libraries::KlibBodyClassContract,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let Some(constructors) = crate::klib_lowering::initializing_constructors(class, bodies) else {
        return Ok(Vec::new());
    };
    for identity in &constructors {
        let Some((_, realization)) = platform.external_callable_by_dependency(identity) else {
            return Ok(Vec::new());
        };
        let Some(constructor) = realization.klib_body_callable() else {
            return Ok(Vec::new());
        };
        // A class whose constructor has no serialized declaration, such as one of a module
        // compiled from source alongside, is realized from its own declarations, never
        // materialized from a KLIB.
        if bodies.function_has_body(identity).is_none() {
            return Ok(Vec::new());
        }
        let superclasses = superclass_realizations(platform, bodies, identity);
        let admitted =
            with_realized_declarations(callees.with_declaration(constructor), &superclasses)
                .constructor_initialization_callees(identity, bodies)
                .map_err(|reason| format!("an invalid class initialization: {reason:?}"))?
                .is_some();
        if !admitted {
            return Ok(Vec::new());
        }
    }
    Ok(constructors)
}

/// The realizations of the superclass constructors a class's primary constructor `identity`
/// delegates through. Admitting the class's initialization admits theirs, which reads their
/// declarations, so a closure records them first.
pub(super) fn superclass_realizations(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Vec<crate::libraries::ExternalCallableRealization> {
    let mut realizations = Vec::new();
    let mut constructor = identity.clone();
    let mut visited = HashSet::default();
    while let Some(superclass) =
        crate::klib_lowering::delegated_superclass_constructor(bodies, &constructor)
    {
        if !visited.insert(superclass.clone()) {
            break;
        }
        let Some((_, realization)) = platform.external_callable_by_dependency(&superclass) else {
            break;
        };
        realizations.push(realization);
        constructor = superclass;
    }
    realizations
}

/// `facts` with the declarations of `realizations`.
pub(super) fn with_realized_declarations<'a>(
    mut facts: crate::klib_lowering::KlibCalleeFacts<'a>,
    realizations: &'a [crate::libraries::ExternalCallableRealization],
) -> crate::klib_lowering::KlibCalleeFacts<'a> {
    for selected in realizations
        .iter()
        .filter_map(crate::libraries::ExternalCallableRealization::klib_body_callable)
    {
        facts.add_declaration(selected);
    }
    facts
}

/// The constructors which materialize the ordinary class declaring the member `identity`, one
/// of which created every instance the member is called on. Empty when no unit materializes it.
pub(super) fn member_class_constructors(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    identity: &KlibDependencyCallable,
) -> Result<Vec<KlibDependencyCallable>, String> {
    let Some((_, realization)) = platform.external_callable_by_dependency(identity) else {
        return Ok(Vec::new());
    };
    let Some(selected) = realization.klib_body_callable() else {
        return Ok(Vec::new());
    };
    match selected.class_contract() {
        Some(class)
            if !class.is_value
                && class.kind != crate::libraries::TypeKind::Enum
                && class.emits_members()
                && selected.kind() == ExternalCallableKind::Member =>
        {
            ordinary_class_constructors(platform, bodies, callees, class)
        }
        _ => Ok(Vec::new()),
    }
}

/// The checked edge facts the KLIB member hierarchy proved for `selected`: its inherited semantic
/// role and exact overridden declarations. A target recognizes a specially implemented member
/// through those facts.
fn member_edge(
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    selected: KlibBodyCallable<'_>,
) -> Result<crate::klib_lowering::CallEdge, String> {
    // The hierarchy decorates function calls. A property accessor is read as its property, which
    // carries neither a call role nor function override edges.
    if matches!(
        selected.identity().declaration,
        crate::libraries::KlibDeclarationSignature::Accessor(_)
    ) {
        return Ok(crate::klib_lowering::CallEdge::default());
    }
    callees
        .member_edge(selected.identity())
        .cloned()
        .ok_or_else(|| {
            format!(
                "the checker stored no member edge for KLIB declaration {:?}",
                selected.identity()
            )
        })
}

/// Whether the provider's interface accessor is called through the receiver's dispatch slot.
fn dispatches_interface_accessor(declaration: &ExternalCallableRealization) -> bool {
    declaration.kind == ExternalCallableKind::Member
        && declaration.callable.member_realization == crate::libraries::MemberRealization::Dispatch
        && declaration.callable.compiler_intrinsic.is_none()
        && declaration.klib_body_accessor.is_some()
        && declaration
            .klib_body_class_contract
            .as_ref()
            .is_some_and(crate::libraries::KlibBodyClassContract::emits_default_members)
}

/// Whether `identity` is a final member with a body of a class the target lays out, which a unit
/// emits from that body as a function of its receiver instead of leaving it to the target.
pub(super) fn is_emitted_represented_member(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> bool {
    platform
        .external_callable_by_dependency(identity)
        .is_some_and(|(_, realization)| {
            realization.klib_body_callable().is_some_and(|selected| {
                selected.kind() == ExternalCallableKind::Member
                    && selected.class_contract().is_some_and(|class| {
                        crate::klib_lowering::emits_represented_final_member(
                            selected, class, bodies,
                        )
                    })
            })
        })
        && bodies.function_has_body(identity) == Some(true)
}

/// Whether `identity` is a member of a class no support unit materializes. Support bodies call it
/// through its declaration, or decline the call, so its body is never walked.
pub(super) fn is_external_member(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    identity: &KlibDependencyCallable,
) -> Result<bool, String> {
    let Some((_, realization)) = platform.external_callable_by_dependency(identity) else {
        return Ok(false);
    };
    let Some(selected) = realization.klib_body_callable() else {
        return Ok(false);
    };
    is_outside_units(platform, bodies, callees, selected)
}

/// Whether `callable` is a member of a class no support unit materializes, a builtin type of the
/// common type model included: a target which realizes declarations outside its emitted bodies
/// realizes it, and body lowering declines a call of it for any other target.
fn is_outside_units(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    callees: &crate::klib_lowering::KlibCalleeFacts<'_>,
    callable: KlibBodyCallable<'_>,
) -> Result<bool, String> {
    Ok(callable.kind() == ExternalCallableKind::Member
        && !is_materialized_class_member(platform, bodies, callees, callable)?)
}

/// The primary constructor of the unsigned array class `classifier`, by which the unit selects
/// the class: the source has no construction or member of the class of its own to select it by.
pub(super) fn array_class_primary_constructor(
    platform: &dyn SemanticPlatform,
    classifier: crate::types::TypeName,
) -> Option<(crate::fir::ExternalCallableId, ExternalCallableRealization)> {
    let class = platform
        .klib_body_class_contract(classifier)
        .filter(crate::libraries::KlibBodyClassContract::is_array_value_class)?;
    platform.external_callable_by_dependency(&class.primary_constructor_dependency()?)
}

/// Walk the overrides the unsigned array class `classifier` dispatches to, for a source that holds
/// a value of the class.
fn walk_array_class_overrides(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    classifier: crate::types::TypeName,
    state: &mut ClosureState<'_, '_>,
) -> Result<(), String> {
    let Some((_, realization)) = array_class_primary_constructor(platform, classifier) else {
        return Err(format!(
            "the unsigned array class {} has no primary constructor to select its overrides by",
            classifier.render()
        ));
    };
    let Some(selected) = realization.klib_body_callable() else {
        return Err(format!(
            "the primary constructor of the unsigned array class {} has no library body",
            classifier.render()
        ));
    };
    walk_value_class_overrides(platform, bodies, selected, state, ArrayEdges::Required)
}

/// Whether the checker must have frozen an unsigned array class's override edges for a walk.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrayEdges {
    /// The source holds a value of the class: its overrides dispatch from it, so the checker
    /// froze their edges, and a class without them is an invariant failure.
    Required,
    /// A body only names the class (a construction, a member, a signature): the checker froze
    /// edges for it only if a checked body reached a value of it, and none is nothing to walk.
    IfFrozen,
}

/// Walk the overrides a boxed instance of the value class `selected` belongs to dispatches to:
/// each one with an exact provider declaration, as are the declarations it overrides, is walked
/// with the class. The unit leaves any other slot unrealized.
fn walk_value_class_overrides(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    selected: crate::libraries::KlibBodyCallable<'_>,
    state: &mut ClosureState<'_, '_>,
    array_edges: ArrayEdges,
) -> Result<(), String> {
    let overrides = crate::klib_lowering::value_class_overrides(selected, bodies)
        .map_err(|reason| format!("an invalid value class member: {reason:?}"))?;
    if let Some(class) = selected
        .class_contract()
        .filter(|class| class.is_array_value_class())
    {
        let frozen = overrides.iter().any(|value| {
            state
                .capabilities
                .callees
                .member_edge(&value.identity)
                .is_some()
        });
        if !frozen {
            return match array_edges {
                ArrayEdges::IfFrozen => Ok(()),
                ArrayEdges::Required => Err(format!(
                    "the checker froze no override edge of the unsigned array class {} that the source holds",
                    class.classifier.render()
                )),
            };
        }
    }
    let provided =
        |identity: &KlibDependencyCallable| platform.external_callable_by_dependency(identity);
    for value_override in overrides {
        if provided(&value_override.identity).is_none()
            || !value_override
                .overridden
                .iter()
                .all(|overridden| provided(overridden).is_some())
        {
            continue;
        }
        for overridden in value_override.overridden {
            if state.declared.insert(overridden.clone()) {
                state
                    .declarations
                    .push(provided(&overridden).expect("checked above"));
            }
        }
        if state.dispatched.insert(value_override.identity.clone()) {
            state
                .pending
                .push_back((value_override.identity, selected.class_contract().cloned()));
        }
    }
    Ok(())
}

/// Whether a body reachable from `roots` makes a call the target rewrites into a construction of
/// the constructors it adds. The rewrite introduces them after the body's serialized edges were
/// read, so the unit roots them like any other constructor, which lays out their superclasses
/// beside them.
pub(super) fn reads_rewritten_call(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    roots: &[KlibBodyCallable<'_>],
    rewrites: &dyn Fn(&ExternalCallableRealization) -> bool,
) -> bool {
    let mut seen: HashSet<KlibDependencyCallable> = HashSet::default();
    let mut pending: Vec<KlibDependencyCallable> =
        roots.iter().map(|root| root.identity().clone()).collect();
    while let Some(identity) = pending.pop() {
        if !seen.insert(identity.clone()) {
            continue;
        }
        let Ok(body) = crate::klib_lowering::emitted_body(bodies, &identity) else {
            continue;
        };
        for callee in &body.callables {
            if platform
                .external_callable_by_dependency(callee)
                .is_some_and(|(_, realization)| rewrites(&realization))
            {
                return true;
            }
        }
        pending.extend(body.callables.iter().cloned());
    }
    false
}

/// The objects the target reads for the classes the `typeOf` calls reachable from `roots` and
/// from the emitted source are bound to. The unit roots them with its other objects, so it is cut
/// once, with the hierarchy of each laid out beside it.
pub(super) fn bound_companions(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    roots: &[KlibBodyCallable<'_>],
    source_calls: &[SourceTypedCall],
    bound_objects: &dyn Fn(&[crate::types::TypeName]) -> Vec<crate::types::TypeName>,
    reads_realized: &dyn Fn(crate::types::TypeName) -> bool,
) -> Vec<crate::libraries::KlibBodyClassContract> {
    let classes = type_of_bound_classes(platform, bodies, roots, source_calls);
    let mut companions: Vec<crate::libraries::KlibBodyClassContract> = Vec::new();
    for companion in bound_objects(&classes) {
        if reads_realized(companion) || companions.iter().any(|known| known.classifier == companion)
        {
            continue;
        }
        if let Some(class) = platform
            .klib_body_class_contract(companion)
            .filter(|class| class.declares_instances() && class.emits_members())
        {
            companions.push(class);
        }
    }
    companions
}

/// The classes the `typeOf` calls of the bodies reachable from `roots` and of the emitted source
/// are bound to. A body binds a type parameter of its own to a class only through a call that
/// passes it to a callee whose parameter reaches `typeOf`, so the parameters that do are found to
/// a fixed point. Reachability follows the serialized call edges, which includes every body the
/// closure may walk.
fn type_of_bound_classes(
    platform: &dyn SemanticPlatform,
    bodies: &KlibDeclarationBodies,
    roots: &[KlibBodyCallable<'_>],
    source_calls: &[SourceTypedCall],
) -> Vec<crate::types::TypeName> {
    use crate::klib_libraries::EmittedTypeArgument;
    let is_type_of = |callee: &KlibDependencyCallable| {
        platform
            .external_callable_by_dependency(callee)
            .is_some_and(|(_, realization)| crate::backend::target_calls::is_type_of(&realization))
    };
    let mut seen: HashSet<KlibDependencyCallable> = HashSet::default();
    let mut pending: Vec<KlibDependencyCallable> = roots
        .iter()
        .map(|root| root.identity().clone())
        .chain(source_calls.iter().map(|(callee, _)| callee.clone()))
        .collect();
    let mut walked = Vec::new();
    while let Some(identity) = pending.pop() {
        if !seen.insert(identity.clone()) {
            continue;
        }
        let Ok(body) = crate::klib_lowering::emitted_body(bodies, &identity) else {
            continue;
        };
        pending.extend(body.callables.iter().cloned());
        // An inline callee is expanded into its caller, so its body is not a separate callable.
        pending.extend(body.typed_calls.iter().map(|call| call.callee.clone()));
        if !body.typed_calls.is_empty() {
            walked.push((identity, body));
        }
    }
    if walked.is_empty() && source_calls.is_empty() {
        return Vec::new();
    }
    let mut reaching: HashSet<(KlibDependencyCallable, usize)> = HashSet::default();
    let mut classes: Vec<crate::types::TypeName> = Vec::new();
    let mut grew = true;
    while grew {
        grew = false;
        for (holder, body) in &walked {
            for call in &body.typed_calls {
                let callee_is_type_of = is_type_of(&call.callee);
                for (ordinal, argument) in call.arguments.iter().enumerate() {
                    if !(callee_is_type_of && ordinal == 0
                        || reaching.contains(&(call.callee.clone(), ordinal)))
                    {
                        continue;
                    }
                    match argument {
                        Some(EmittedTypeArgument::Parameter(index)) => {
                            grew |= reaching.insert((holder.clone(), *index));
                        }
                        Some(EmittedTypeArgument::Class(class)) if !classes.contains(class) => {
                            classes.push(*class);
                        }
                        Some(EmittedTypeArgument::Class(_)) | None => {}
                    }
                }
            }
        }
    }
    for (callee, arguments) in source_calls {
        let callee_is_type_of = is_type_of(callee);
        for (ordinal, argument) in arguments.iter().enumerate() {
            let Some(class) = argument else { continue };
            if (callee_is_type_of && ordinal == 0 || reaching.contains(&(callee.clone(), ordinal)))
                && !classes.contains(class)
            {
                classes.push(*class);
            }
        }
    }
    classes
}

/// A library callee the emitted source calls, with the classes it gives its type parameters, by
/// the ordinal of the parameter each binds.
pub(super) type SourceTypedCall = (KlibDependencyCallable, Vec<Option<crate::types::TypeName>>);

/// The library calls `source` emits that name type arguments, each argument by the ordinal of the
/// callee's type parameter it binds, and only where it is a class.
pub(super) fn source_typed_calls(
    source: &CheckedIrFile<'_>,
) -> Result<Vec<SourceTypedCall>, String> {
    let mut calls = Vec::new();
    for (expression, target, construction) in emitted_file_targets(source)? {
        if construction {
            continue;
        }
        let IrExpr::Call { callee, .. } = source.ir.expr(expression) else {
            continue;
        };
        let Callee::External { substitutions, .. } = &**callee else {
            continue;
        };
        let Some(callable) = source
            .callables
            .callable(target)
            .and_then(|callable| callable.dependency_callable.clone())
        else {
            continue;
        };
        let mut arguments: Vec<Option<crate::types::TypeName>> = Vec::new();
        for substitution in substitutions {
            let crate::fir::FirTypeParameterRef::External { ordinal, .. } = substitution.parameter
            else {
                continue;
            };
            let ordinal = ordinal as usize;
            if arguments.len() <= ordinal {
                arguments.resize(ordinal + 1, None);
            }
            arguments[ordinal] = substitution.value.non_null().obj_internal();
        }
        if arguments.iter().any(Option::is_some) {
            calls.push((callable, arguments));
        }
    }
    Ok(calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrFile, IrFunction};
    use crate::types::Ty;

    #[test]
    fn intrinsic_scalar_roots_ignore_orphan_external_call_nodes() {
        let mut ir = IrFile::default();
        let live_target = crate::fir::ExternalCallableId::from_raw(17);
        let orphan_target = crate::fir::ExternalCallableId::from_raw(23);
        let call = |ir: &mut IrFile, target| {
            ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::External {
                    delegated_forwarder: None,
                    target,
                    default_provider: None,
                    params: Vec::new(),
                    ret: Ty::Unit,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            })
        };
        let body = call(&mut ir, live_target);
        call(&mut ir, orphan_target);
        ir.add_fun(IrFunction {
            name: "emitted".to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let mut expected = HashSet::default();
        expected.insert(live_target);
        let actual = emitted_dependency_targets(&ir, |_, _| Ok(None))
            .unwrap()
            .into_iter()
            .map(|(_, target, _)| target)
            .collect::<HashSet<_>>();
        assert_eq!(actual, expected);
    }

    /// A non-public member of a public class that its library serializes with a body, as one no
    /// provider records is, is called by a body of any class, and by a top-level function, of that
    /// library: the emission walk resolves each internal member to its declaring class from a
    /// caller that is another class and from a caller that is none, and refuses a private member
    /// from both (only its own class calls those).
    #[test]
    fn an_unrecorded_member_is_emitted_with_its_class_for_any_caller() {
        let (libraries, holder, other, members) =
            crate::klib_libraries::tests::unrecorded_members::non_public_member_library();
        let bodies = libraries.declaration_bodies();
        assert_ne!(other.classifier, holder.classifier);
        let mut internal = 0;
        for identity in &members {
            let from_top_level = unpublished_member_class(&libraries, bodies, identity);
            if is_private_member(bodies, identity) {
                assert!(
                    from_top_level.is_none(),
                    "{identity:?} is private, so no top-level function calls it"
                );
                continue;
            }
            internal += 1;
            let from_top_level = from_top_level.unwrap_or_else(|| {
                panic!("{identity:?} is internal, so a top-level body may call it")
            });
            let from_other_class =
                private_member_class(&libraries, bodies, identity, other.clone()).unwrap_or_else(
                    || panic!("{identity:?} is internal, so another class's body may call it"),
                );
            assert_eq!(from_top_level.classifier, holder.classifier);
            assert_eq!(from_other_class.classifier, holder.classifier);
        }
        assert!(
            internal > 0,
            "Holder declares an internal member with a body"
        );
    }
}
