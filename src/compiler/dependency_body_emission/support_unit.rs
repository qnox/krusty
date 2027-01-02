//! One dependency support unit: the closure of one root category, lowered, laid out and
//! published.

use super::emitted_roots::SourceTypedCall;
use super::*;
use crate::backend::{
    BackendCompilerIntrinsic, DependencyCallableSignature, DependencyClassifier,
    DependencyGetterSignature,
};
use crate::libraries::{KlibBodyCallable, KlibBodyClassContract, SemanticPlatform};

/// How one support unit ended.
pub(super) enum UnitFlow {
    /// The unit has nothing to emit.
    Skip,
    /// A diagnostic was reported; emission stops.
    Abort,
    /// The unit's nested dependency outputs, then its own.
    Emitted(Vec<Artifact>, Vec<Artifact>),
}

/// What every support unit of one emission reads: the program's selected roots and the target's
/// answers about them, fixed before the first unit is closed.
pub(super) struct UnitInputs<'a, 'ir, B> {
    pub(super) symbols: &'a PassTwoSymbols,
    pub(super) backend: &'a B,
    pub(super) platform: &'a dyn SemanticPlatform,
    pub(super) bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
    pub(super) intrinsics: &'a crate::klib_libraries::KlibIntrinsicFacts,
    pub(super) anchor: &'a DependencyAnchor<'a>,
    pub(super) uses: &'a [DependencyUse<'a, 'ir>],
    pub(super) module_facts: &'a BackendModuleFacts,
    pub(super) selected: &'a [KlibBodyCallable<'a>],
    pub(super) callees: &'a KlibCalleeFacts<'a>,
    pub(super) dispatched_classes: &'a [TypeName],
    pub(super) dispatched_calls: &'a HashSet<KlibDependencyCallable>,
    pub(super) source_typed_calls: &'a [SourceTypedCall],
    pub(super) redeclared: &'a [TypeName],
    pub(super) root_objects: &'a [KlibBodyClassContract],
    pub(super) boxed_arrays: &'a [TypeName],
    pub(super) omitted_members: &'a [KlibDependencyCallable],
    pub(super) source_exports: &'a HashSet<&'a KlibDependencyCallable>,
    pub(super) entries_factory: &'a Option<KlibDependencyCallable>,
    pub(super) checked_facts: &'a crate::ir::CheckedKlibDependencyFacts,
    pub(super) facts: &'a crate::libraries::DependencyBodyFacts<'a>,
    pub(super) target_represents_classifier: &'a dyn Fn(DependencyClassifier) -> bool,
    pub(super) target_leaves_member: &'a dyn Fn(DependencyCallableSignature<'_>) -> bool,
    pub(super) target_realizes_intrinsic: &'a dyn Fn(BackendCompilerIntrinsic) -> bool,
    pub(super) target_realizes_callable: &'a dyn Fn(DependencyCallableSignature<'_>) -> bool,
    pub(super) target_realizes_getter: &'a dyn Fn(DependencyGetterSignature<'_>) -> bool,
    pub(super) bound_objects_of: &'a dyn Fn(&[TypeName]) -> Vec<TypeName>,
    /// The constructors the target's rewrites build for the calls the library bodies make.
    pub(super) added_constructors: &'a [crate::libraries::ExternalCallableRealization],
    pub(super) target_added_constructors:
        Option<crate::backend::target_calls::TargetAddedConstructors>,
}

pub(super) fn emit_support_unit<'a, B: Backend>(
    inputs: &UnitInputs<'a, '_, B>,
    requires_intrinsic_link: bool,
    mut roots: Vec<KlibBodyCallable<'a>>,
    state: &mut B::State,
    support_state: &mut DependencySupportState,
    diags: &mut DiagSink,
) -> UnitFlow {
    let UnitInputs {
        symbols,
        backend,
        platform,
        bodies,
        intrinsics,
        anchor,
        uses,
        module_facts,
        selected,
        callees,
        dispatched_classes,
        dispatched_calls,
        source_typed_calls,
        redeclared,
        root_objects,
        boxed_arrays: all_boxed_arrays,
        omitted_members,
        source_exports,
        entries_factory,
        checked_facts,
        facts,
        target_represents_classifier,
        target_leaves_member,
        target_realizes_intrinsic,
        target_realizes_callable,
        target_realizes_getter,
        bound_objects_of,
        added_constructors,
        target_added_constructors,
    } = *inputs;
    // Intrinsic support may have emitted an ordinary root transitively in the preceding unit.
    roots.retain(|root| {
        !support_state.emitted.contains_key(root.identity())
            && !support_state.in_progress.contains_key(root.identity())
    });
    // A call of `typeOf` names its type argument only once a body binds it, through the calls
    // that pass its type parameter along: the classes it ends up bound to are decided once,
    // from the bodies reachable from the roots and the source's own calls, and the objects
    // the target reads for them are roots like any other the unit reads.
    let bound_companions = if requires_intrinsic_link {
        Vec::new()
    } else {
        emitted_roots::bound_companions(
            platform,
            bodies,
            &roots,
            source_typed_calls,
            &bound_objects_of,
            &|companion| {
                support_state.materialized_classes.contains_key(&companion)
                    || support_state.materializing_classes.contains_key(&companion)
                    || redeclared.contains(&companion)
            },
        )
    };
    let mut root_objects: Vec<_> = if requires_intrinsic_link {
        Vec::new()
    } else {
        // The intrinsic support unit above may have materialized an object the source also reads.
        root_objects
            .iter()
            .filter(|object| {
                !support_state
                    .materialized_classes
                    .contains_key(&object.classifier)
                    && !support_state
                        .materializing_classes
                        .contains_key(&object.classifier)
            })
            .cloned()
            .chain(bound_companions.into_iter().filter(|companion| {
                !root_objects
                    .iter()
                    .any(|known| known.classifier == companion.classifier)
            }))
            .collect()
    };
    let boxed_arrays: &[_] = if requires_intrinsic_link {
        &[]
    } else {
        all_boxed_arrays
    };
    let forwarded_members: Vec<KlibDependencyCallable> = if requires_intrinsic_link {
        Vec::new()
    } else {
        omitted_members
            .iter()
            .filter(|identity| {
                bodies.function_has_body(identity) == Some(false)
                    && !source_exports.contains(identity)
                    && !support_state.default_forwarders.contains(identity)
            })
            .cloned()
            .collect()
    };
    let coroutine_base_realization = (!requires_intrinsic_link)
        .then(|| {
            symbols
                .coroutine_runtime()
                .and_then(|runtime| runtime.base)
                .and_then(|base| {
                    platform
                        .external_callable(base.constructor)
                        .map(|realization| (base.class, realization))
                })
        })
        .flatten();
    let mut roots: Vec<KlibBodyCallable<'_>> = roots;
    if roots.is_empty()
        && root_objects.is_empty()
        && boxed_arrays.is_empty()
        && forwarded_members.is_empty()
    {
        return UnitFlow::Skip;
    }
    let program = program_redeclarations(uses, redeclared.iter().copied());
    let mut declarations_store;
    let mut delegation_chains_store;
    let mut extended_checked_facts = None;
    let mut added_coroutine_base: Option<KlibBodyCallable<'_>> = None;
    let (mut unit, callees, forwarders) = loop {
        let Some(mut externals) = rebound_externals(
            platform,
            &support_state.emitted,
            &support_state.in_progress,
            diags,
        ) else {
            return UnitFlow::Abort;
        };
        // An enum or object an earlier unit materialized, or one an enclosing unit is
        // materializing, keeps its one set of constants, or its one instance, there; this unit
        // reads them through that unit's exports.
        let mut unit = DependencyBodyUnit::reading_realized_classes(
            support_state
                .materialized_classes
                .keys()
                .chain(support_state.materializing_classes.keys())
                .copied()
                .chain(redeclared.iter().copied()),
            symbols.reference(),
        )
        .linking_program_redeclarations(program.clone())
        .presetting_constant_statics(backend.presets_constant_top_level_initializers())
        .adding_members_to_realized_classes(backend.adds_members_to_realized_classes())
        .reading_external_statics(support_state.materialized_statics.clone())
        .with_initialized_files(support_state.initialized_files.clone());
        let mut extended_callees = None;
        if let Some(base_ctor) = added_coroutine_base {
            if extended_checked_facts.is_none() {
                extended_checked_facts = Some(
                    match crate::compiler::checked_klib_bodies::for_checked_klib_bodies_reading(
                        platform,
                        bodies,
                        selected.iter().copied().chain(std::iter::once(base_ctor)),
                        dispatched_classes,
                        &[],
                        target_added_constructors,
                    ) {
                        Ok(facts) => facts,
                        Err(error) => {
                            diags.internal_error(
                                Span::new(0, 0),
                                format!("internal error: {error}"),
                            );
                            return UnitFlow::Abort;
                        }
                    },
                );
            }
            if let Some(extended_facts) = extended_checked_facts.as_ref() {
                extended_callees = Some(
                    KlibCalleeFacts::new(
                        selected.iter().copied().chain(std::iter::once(base_ctor)),
                    )
                    .with_checked_dependency_facts(extended_facts)
                    .with_enum_entries_factory(entries_factory.clone())
                    .with_target_classifiers(&target_represents_classifier)
                    .with_target_left_members(&target_leaves_member),
                );
            }
        }
        let unit_callees = extended_callees.as_ref().unwrap_or(callees);
        let closure = {
            let capabilities = DependencyLeafCapabilities {
                unit: &unit,
                callees: unit_callees,
                target_realizes_bodyless: backend.realizes_bodyless_dependency_support(),
                target_imports_wasm_functions: backend.imports_wasm_functions(),
                target_imports_js_externals: backend.imports_js_externals(),
                target_realizes_intrinsic: &target_realizes_intrinsic,
                target_realizes_callable: &target_realizes_callable,
                target_realizes_getter: &target_realizes_getter,
                target_represents_classifier: &target_represents_classifier,
                target_boxes_arrays_by_overrides: backend.boxes_array_value_classes_by_overrides(),
            };
            let phase_clock = crate::trace::Stopwatch::start();
            // The bodies the closure reaches, which include the members a materialized class's
            // construction and dispatch reach and no root's call edge names, bind `typeOf` classes
            // too. Their objects are roots of this unit, so the closure is closed again over them
            // until no reached body binds a class whose object the unit has not rooted: one unit
            // holds a companion with the hierarchy above it, and none is cut for it afterwards. A
            // body only the closure reaches may also make a call the target rewrites into a
            // construction no serialized edge names, so the constructors the rewrite adds are
            // rooted and the closure is cut again with them.
            let closure = loop {
                let closure = match emitted_roots::declarations(
                    platform,
                    bodies,
                    intrinsics,
                    emitted_roots::ClosureRoots {
                        callables: &roots,
                        objects: &root_objects,
                        boxed_arrays,
                        dispatched_calls,
                        expansion_copies: facts.inline_bodies(),
                        forwarded: &forwarded_members,
                    },
                    &externals,
                    &capabilities,
                    !requires_intrinsic_link,
                ) {
                    Ok(closure) => closure,
                    Err(error) => {
                        diags.error(
                            Span::new(0, 0),
                            format!("cannot close a selected ordinary KLIB body: {error}"),
                        );
                        return UnitFlow::Abort;
                    }
                };
                if requires_intrinsic_link {
                    break closure;
                }
                let missing: Vec<_> = added_constructors
                    .iter()
                    .filter_map(|realization| realization.klib_body_callable())
                    .filter(|root| {
                        !roots
                            .iter()
                            .any(|known| known.identity() == root.identity())
                    })
                    .collect();
                let reached: Vec<_> = roots
                    .iter()
                    .copied()
                    .chain(
                        closure
                            .declarations
                            .iter()
                            .filter_map(|(_, declaration)| declaration.klib_body_callable()),
                    )
                    .collect();
                let more = emitted_roots::bound_companions(
                    platform,
                    bodies,
                    &reached,
                    source_typed_calls,
                    &bound_objects_of,
                    &|companion| {
                        support_state.materialized_classes.contains_key(&companion)
                            || support_state.materializing_classes.contains_key(&companion)
                            || redeclared.contains(&companion)
                            || root_objects
                                .iter()
                                .any(|known| known.classifier == companion)
                    },
                );
                let adds_constructors = !missing.is_empty()
                    && target_added_constructors.is_some_and(|added| {
                        emitted_roots::reads_rewritten_call(
                            platform,
                            bodies,
                            &reached,
                            &added.rewrites,
                        )
                    });
                if more.is_empty() && !adds_constructors {
                    break closure;
                }
                drop(reached);
                root_objects.extend(more);
                if adds_constructors {
                    roots.extend(missing);
                }
            };
            crate::trace_compiler!(
                "phase",
                "  close the reachable dependency declarations {:?}",
                phase_clock.elapsed()
            );
            closure
        };
        let emitted_roots::FrozenClosure {
            declarations,
            authorized_member_edges,
            js_externals,
            indices_bounds,
            read_classes,
            dispatched,
            private_member_classes,
            object_defaults,
        } = closure;
        // A constructor root delegates through the superclass constructors above it; lowering
        // admits its initialization with each of their declarations.
        delegation_chains_store = roots
            .iter()
            .filter(|root| root.kind() == crate::libraries::ExternalCallableKind::Constructor)
            .flat_map(|root| {
                emitted_roots::superclass_realizations(platform, bodies, root.identity())
            })
            .collect::<Vec<_>>();
        declarations_store = declarations;
        if let Some(base_ctor) = added_coroutine_base {
            if extended_checked_facts.is_none() {
                extended_checked_facts = Some(
                    match crate::compiler::checked_klib_bodies::for_checked_klib_bodies_reading(
                        platform,
                        bodies,
                        selected.iter().copied().chain(std::iter::once(base_ctor)),
                        dispatched_classes,
                        &[],
                        target_added_constructors,
                    ) {
                        Ok(facts) => facts,
                        Err(error) => {
                            diags.internal_error(
                                Span::new(0, 0),
                                format!("internal error: {error}"),
                            );
                            return UnitFlow::Abort;
                        }
                    },
                );
            }
        }
        let unit_checked_facts = extended_checked_facts.as_ref().unwrap_or(checked_facts);
        let callees = KlibCalleeFacts::with_reference_declarations(
            selected
                .iter()
                .copied()
                .chain(added_coroutine_base.into_iter()),
            declarations_store
                .iter()
                .filter_map(|(target, declaration)| {
                    declaration
                        .klib_body_callable()
                        .map(|callable| (*target, callable))
                }),
        )
        .with_checked_dependency_facts(unit_checked_facts)
        .with_authorized_member_edges(authorized_member_edges)
        .with_js_externals(js_externals)
        .with_indices_bounds(indices_bounds)
        .with_read_classes(read_classes)
        .with_private_member_classes(private_member_classes)
        .with_object_defaults(object_defaults)
        .with_enum_entries_factory(entries_factory.clone())
        .with_target_classifiers(&target_represents_classifier)
        .with_target_left_members(&target_leaves_member)
        .with_expansion_copies(facts.inline_bodies());
        let callees = emitted_roots::with_realized_declarations(callees, &delegation_chains_store);
        {
            let capabilities = DependencyLeafCapabilities {
                unit: &unit,
                callees: &callees,
                target_realizes_bodyless: backend.realizes_bodyless_dependency_support(),
                target_imports_wasm_functions: backend.imports_wasm_functions(),
                target_imports_js_externals: backend.imports_js_externals(),
                target_realizes_intrinsic: &target_realizes_intrinsic,
                target_realizes_callable: &target_realizes_callable,
                target_realizes_getter: &target_realizes_getter,
                target_represents_classifier: &target_represents_classifier,
                target_boxes_arrays_by_overrides: backend.boxes_array_value_classes_by_overrides(),
            };
            if !prepare_bodyless_externals(
                platform,
                bodies,
                intrinsics,
                // A member that dispatch reaches is emitted with its class although no walked body
                // calls it, so its body's leaves are prepared as a root's are.
                BodylessReach {
                    walked_from: roots
                        .iter()
                        .map(|root| root.identity().clone())
                        .chain(dispatched)
                        .collect(),
                    // A forwarded member is an edge of the unit, called by the forwarder it builds.
                    edges: forwarded_members.clone(),
                },
                &capabilities,
                &mut externals,
                diags,
            ) {
                return UnitFlow::Abort;
            }
        }
        let phase_clock = crate::trace::Stopwatch::start();
        for &callable in &roots {
            if let Err(decline) = unit.lower_root_with_declarations(
                callable, bodies, &callees, intrinsics, &externals, platform,
            ) {
                if requires_intrinsic_link && !decline.is_internal_inconsistency() {
                    // A wrapper whose body uses a form lowering does not model yet is not support: the
                    // declined body left the unit as it was, and the backend declines its call sites.
                    crate::trace_compiler!("lower", "intrinsic support root declined: {decline}");
                    continue;
                }
                diags.error(
                    Span::new(0, 0),
                    format!("cannot lower a selected KLIB dependency body: {decline}"),
                );
                return UnitFlow::Abort;
            }
        }
        let mut forwarders = Vec::new();
        for identity in &forwarded_members {
            match unit.lower_default_forwarder(
                identity, bodies, &callees, intrinsics, &externals, platform,
            ) {
                Ok(Some(function)) => forwarders.push((identity.clone(), function)),
                Ok(None) => {}
                Err(decline) => {
                    diags.error(
                        Span::new(0, 0),
                        format!("cannot lower the default entry of a dependency member: {decline}"),
                    );
                    return UnitFlow::Abort;
                }
            }
        }
        for object in &root_objects {
            let class = callees
                .read_class(object.classifier)
                .expect("the closure froze the objects the source reads");
            if let Err(decline) =
                unit.lower_object(class, bodies, &callees, intrinsics, &externals, platform)
            {
                diags.error(
                    Span::new(0, 0),
                    format!("cannot lower a library object the source reads: {decline}"),
                );
                return UnitFlow::Abort;
            }
        }
        crate::trace_compiler!(
            "phase",
            "  lower the dependency bodies to common IR {:?}",
            phase_clock.elapsed()
        );
        // Common coroutine lowering turns a suspend body in this unit into a state machine
        // extending `CoroutineImpl` / `ContinuationImpl`. Materialize that base inside the unit
        // before planning its class layouts when no earlier unit laid it out.
        if !unit.ir().suspend_funs.is_empty() {
            if let Some((base_class, realization)) = coroutine_base_realization.as_ref() {
                if unit.ir().class_id_by_name(*base_class).is_none()
                    && !target_represents_classifier(*base_class)
                    && !support_state.materialized_classes.contains_key(base_class)
                    && !support_state.materializing_classes.contains_key(base_class)
                    && !redeclared.contains(base_class)
                {
                    if let Some(base_ctor) = realization.klib_body_callable() {
                        if !roots
                            .iter()
                            .any(|known| known.identity() == base_ctor.identity())
                            && !support_state.emitted.contains_key(base_ctor.identity())
                            && !support_state.in_progress.contains_key(base_ctor.identity())
                        {
                            added_coroutine_base = Some(base_ctor);
                            roots.push(base_ctor);
                            continue;
                        }
                    }
                }
            }
        }
        if unit.callable_functions().next().is_none()
            && unit.initializing_constructors().next().is_none()
            && forwarders.is_empty()
        {
            return UnitFlow::Skip;
        }
        if requires_intrinsic_link && !links_emitted_support(unit.ir(), &externals) {
            diags.internal_error(
            Span::new(0, 0),
            "internal error: authenticated KLIB intrinsic roots lowered without an exact intrinsic or emitted-support edge",
        );
            return UnitFlow::Abort;
        }
        break (unit, callees, forwarders);
    };
    if let Err(error) = unit.ir().validate_determined_types() {
        diags.internal_error(
            Span::new(0, 0),
            format!("internal error: dependency bodies have an undetermined type: {error:?}"),
        );
        return UnitFlow::Abort;
    }
    if let Err(error) = unit.ir().validate_semantic_contracts() {
        diags.internal_error(
            Span::new(0, 0),
            format!("internal error: dependency bodies violate common IR contracts: {error:?}"),
        );
        return UnitFlow::Abort;
    }

    let materialized = unit
        .materialized_classes()
        .map(|(classifier, identity)| (classifier, identity.clone()))
        .collect::<Vec<_>>();
    let value_classes = materialized
        .iter()
        .filter(|(classifier, _)| {
            unit.ir()
                .class_id_by_name(*classifier)
                .is_some_and(|class| unit.ir().classes[class as usize].is_value)
        })
        .map(|(classifier, _)| *classifier)
        .collect::<crate::fx_hash::HashSet<_>>();
    for (classifier, identity) in &materialized {
        // Current-module representation facts take precedence in the checked backend view.
        // They cannot describe an unrelated imported class with the same unqualified key.
        if uses.iter().any(|use_| {
            use_.facts.classifier(*classifier).is_some()
                || use_.facts.is_body_local(*classifier)
                || use_.file.ir.class_id_by_name(*classifier).is_some()
        }) {
            diags.error(
                Span::new(0, 0),
                "cannot materialize a dependency class that collides with a current-module classifier",
            );
            return UnitFlow::Abort;
        }
        if let Some(previous) = support_state
            .materialized_classes
            .get(classifier)
            .or_else(|| support_state.materializing_classes.get(classifier))
        {
            if previous == identity && value_classes.contains(classifier) {
                // A value class's members spread over units; each one re-reads the class an
                // earlier unit published and emits only its own members.
                continue;
            }
            let message = if previous == identity {
                "cannot materialize an imported class twice in separate dependency support units"
            } else {
                "cannot materialize equal classifier names from different KLIB producers in one target program"
            };
            diags.error(Span::new(0, 0), message);
            return UnitFlow::Abort;
        }
    }
    let statics = unit.materialized_static_entries();
    if statics.iter().any(|entry| {
        support_state
            .materialized_statics
            .contains_key(&entry.identity)
    }) {
        diags.error(
            Span::new(0, 0),
            "cannot store a dependency property twice in separate dependency support units",
        );
        return UnitFlow::Abort;
    }
    let initialized_files = unit.file_initialization_entries();
    if initialized_files
        .iter()
        .any(|(file, _)| support_state.initialized_files.contains(file))
    {
        diags.error(
            Span::new(0, 0),
            "cannot initialize a dependency file twice in separate dependency support units",
        );
        return UnitFlow::Abort;
    }
    let mut exports = DependencyExportSignatures::default();
    for ((module, file), function) in &initialized_files {
        exports.record_instance_entry(
            InstanceEntry::DependencySupport(DependencySupportEntry::FileInitializer {
                module: module.clone().into_boxed_str(),
                file: *file,
            }),
            *function,
        );
    }
    for entry in &statics {
        let module: Box<str> = entry.identity.0.clone().into_boxed_str();
        exports.record_instance_entry(
            InstanceEntry::DependencySupport(DependencySupportEntry::StaticRead {
                module: module.clone(),
                file: entry.field.file,
                slot: entry.field.slot,
            }),
            entry.reader,
        );
        if let Some(writer) = entry.writer {
            exports.record_instance_entry(
                InstanceEntry::DependencySupport(DependencySupportEntry::StaticWrite {
                    module,
                    file: entry.field.file,
                    slot: entry.field.slot,
                }),
                writer,
            );
        }
    }
    if let Err(error) = class_declarations::record(&unit, platform, &callees, &mut exports) {
        diags.internal_error(
            Span::new(0, 0),
            format!("internal error: cannot publish materialized class declarations: {error}"),
        );
        return UnitFlow::Abort;
    }

    let closed = unit
        .callable_functions()
        // A reachable bodyless declaration remains an exact provider edge which the target may
        // realize from its frozen callable fact. It is not emitted code and therefore cannot be
        // published as a dependency export: an export is a trampoline to a body in this unit.
        .filter(|(_, function)| {
            crate::backend::has_standalone_dependency_code(unit.ir(), *function)
        })
        // A public member of an `external` class a library declares is the import a source
        // call of it targets.
        .chain(unit.js_external_members())
        // A synthetic accessor the library generated for an inline function is no provider
        // declaration: only the bodies of this unit call it, so nothing is published for it.
        .filter(|(identity, _)| {
            !(bodies.is_synthetic_accessor(identity)
                && platform.external_callable_by_dependency(identity).is_none())
        })
        // The function standing for a library's `js(…)` function that no provider declares
        // (an internal or file-private one) is called by this unit's bodies only.
        .filter(|(identity, function)| {
            !(unit.is_js_code_wrapper(*function)
                && platform.external_callable_by_dependency(identity).is_none())
        })
        .map(|(identity, function)| (identity.clone(), function))
        .collect::<Vec<_>>();
    for (identity, function) in &closed {
        exports.record_callable(*function, identity.clone());
        if let Some(receiver) = unit.member_receiver(identity) {
            exports.record_member_receiver(*function, receiver);
        }
        if let Some(classifier) = unit.authenticated_singleton_classifier(identity) {
            let inert_platform_singleton =
                bodies.singleton_initialization_is_inert(&identity.module, classifier);
            exports.record_singleton_member_receiver(
                *function,
                classifier,
                !inert_platform_singleton,
            );
        }
        if let Some(&receiver) = unit.ir().singleton_extension_unread_receivers.get(function) {
            let inert_platform_singleton = match receiver.kind() {
                TyKind::Obj(classifier, arguments) => {
                    arguments.is_empty()
                        && bodies.singleton_initialization_is_inert(&identity.module, classifier)
                }
                _ => false,
            };
            exports.record_singleton_extension_unread_receiver(
                *function,
                receiver,
                !inert_platform_singleton,
            );
        }
    }
    // A bodyless member of a class the unit materializes exports no code, but a source call
    // leaving an argument out of it reaches the entry that evaluates the defaults.
    for (identity, function) in unit.callable_functions() {
        if unit.ir().functions[function as usize].body.is_none()
            && crate::backend::default_arguments::publishes_entry(unit.ir(), function)
        {
            exports.record_entry_only_callable(function, identity.clone());
            if let Some(receiver) = unit.member_receiver(identity) {
                exports.record_member_receiver(function, receiver);
            }
        }
    }
    for (identity, function) in &forwarders {
        // The forwarder takes the member's receiver as its first parameter, so the export is
        // that frame: a call enters it with the receiver ahead of the arguments.
        let Some(&receiver) = unit.ir().functions[*function as usize].params.first() else {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: a default forwarder lost its receiver parameter",
            );
            return UnitFlow::Abort;
        };
        exports.record_callable(*function, identity.clone());
        exports.record_member_receiver(*function, receiver);
    }
    support_state
        .default_forwarders
        .extend(forwarders.iter().map(|(identity, _)| identity.clone()));
    let constructors = unit
        .allocating_constructors()
        .map(|(identity, constructor)| (identity.clone(), constructor))
        .collect::<Vec<_>>();
    for (identity, constructor) in &constructors {
        if unit
            .ir()
            .declared_class_self_type(unit.ir().classes[constructor.class as usize].fq_name)
            .is_none()
        {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an allocating constructor lost its checked class self type",
            );
            return UnitFlow::Abort;
        }
        exports.record_constructor(
            crate::backend::ExportedConstructor {
                class: constructor.class,
                secondary: constructor.secondary,
            },
            identity.clone(),
        );
    }
    let mut published = Vec::with_capacity(closed.len());
    for (identity, _) in &closed {
        let Some((_external, realization)) = platform.external_callable_by_dependency(identity)
        else {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: a lowered KLIB dependency body has no exact provider realization",
            );
            return UnitFlow::Abort;
        };
        if realization.dependency_callable.as_ref() != Some(identity) {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: a KLIB dependency body realization changed its exact identity",
            );
            return UnitFlow::Abort;
        }
        // The provider's stored realization is the undecorated declaration. Retain the singleton
        // receiver of the exact checked edge variant which authenticated the serialized header;
        // input order cannot decide the receiver contract published to later support units.
        let singleton_dispatch = match (
            unit.authenticated_singleton_dispatch(identity),
            unit.authenticated_singleton_classifier(identity),
        ) {
            (Some(ty), Some(classifier)) => Some(PublishedSingletonDispatch { ty, classifier }),
            (None, None) => None,
            _ => {
                diags.internal_error(
                Span::new(0, 0),
                "internal error: an authenticated singleton KLIB body lost its exact classifier",
            );
                return UnitFlow::Abort;
            }
        };
        // A value class's box construction is a function of the unit exported under its
        // primary constructor's identity: later units allocate a box through it, as they
        // allocate an ordinary class through its constructor's export.
        let role = if realization.kind == crate::libraries::ExternalCallableKind::Constructor {
            if singleton_dispatch.is_some()
                || !realization
                    .klib_body_class_contract
                    .as_ref()
                    .is_some_and(|contract| contract.is_value)
            {
                diags.internal_error(
                    Span::new(0, 0),
                    "internal error: a constructor emitted as a unit function is not a value class's box construction",
                );
                return UnitFlow::Abort;
            }
            PublishedDependency::AllocatingConstructor
        } else {
            PublishedDependency::Body(singleton_dispatch)
        };
        published.push((identity.clone(), role));
    }
    for (identity, _) in &constructors {
        let Some((_, realization)) = platform.external_callable_by_dependency(identity) else {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an allocating constructor has no exact provider declaration",
            );
            return UnitFlow::Abort;
        };
        if realization.dependency_callable.as_ref() != Some(identity)
            || realization.kind != crate::libraries::ExternalCallableKind::Constructor
        {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an allocating constructor changed its provider role",
            );
            return UnitFlow::Abort;
        }
        published.push((identity.clone(), PublishedDependency::AllocatingConstructor));
    }
    if let Err(identity) = unit.record_builtin_implementation_facts(&callees) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: checked KLIB body has conflicting builtin implementation facts for {identity:?}"
            ),
        );
        return UnitFlow::Abort;
    }
    for (identity, constructor) in unit.initializing_constructors() {
        let Some(class_identity) = exports.classifier(constructor.class) else {
            continue;
        };
        let class = &unit.ir().classes[constructor.class as usize];
        if !class.is_abstract && !class.is_sealed {
            continue;
        }
        let Some((_, realization)) = platform.external_callable_by_dependency(identity) else {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an emitted initializer has no exact provider declaration",
            );
            return UnitFlow::Abort;
        };
        if realization.dependency_callable.as_ref() != Some(identity)
            || realization.kind != crate::libraries::ExternalCallableKind::Constructor
            || realization.declaration_owner
                != Some(crate::types::SemanticCallableOwner::Classifier(
                    class.fq_name,
                ))
            || !realization
                .klib_body_class_contract
                .as_ref()
                .is_some_and(|contract| contract.matches_owner(&identity.module, class.fq_name))
        {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an emitted initializer changed its constructor owner contract",
            );
            return UnitFlow::Abort;
        }
        published.push((
            identity.clone(),
            PublishedDependency::ConstructorInitializer(class_identity.clone()),
        ));
    }
    let classifiers = crate::backend::CheckedBackendClassifiers::new(module_facts, platform);
    let mut callables = match CheckedBackendCallables::freeze_with_class_declarations(
        unit.ir(),
        platform,
        &classifiers,
    ) {
        Ok(callables) => callables,
        Err(error) => {
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: cannot freeze an already-emitted KLIB support call: {error:?}"
                ),
            );
            return UnitFlow::Abort;
        }
    };
    if let Some(protocol) = symbols
        .char_sequence_protocol()
        .filter(|_| backend.appends_char_sequences_by_index())
    {
        if let Err(error) = callables.freeze_char_sequence_protocol(protocol, platform) {
            diags.internal_error(
                Span::new(0, 0),
                format!("internal error: cannot freeze the CharSequence members: {error:?}"),
            );
            return UnitFlow::Abort;
        }
    }
    if let Err(error) = crate::compiler::backend_handoff::record_checked_klib_dependency_facts(
        &mut callables,
        platform,
        dispatched_classes,
        &[],
        target_added_constructors,
    ) {
        diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
        return UnitFlow::Abort;
    }
    if let Err(identity) = crate::compiler::builtin_implementations::record_checked(
        &mut callables,
        unit.ir(),
        symbols.number_runtime(),
        crate::resolve::RepresentedOverrides::new(platform, dispatched_classes),
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: checked KLIB IR has no builtin implementation facts for external member {identity:?}"
            ),
        );
        return UnitFlow::Abort;
    }
    let ordinal = support_state.next_support_unit;
    support_state.next_support_unit += 1;
    let support_module = format!(
        "{}$klib_body${}${ordinal}",
        anchor.module_name,
        anchor.source.raw()
    );
    // A non-public class of a library that the unit names without lowering has no published
    // declaration; the library's own declaration of it supplies the header a backend reads.
    let mut library_local = crate::fx_hash::HashMap::default();
    for name in crate::ir::referenced_classifiers::referenced_classifier_names(unit.ir()) {
        if unit.ir().class_id_by_name(name).is_some()
            || crate::backend::BackendClassifierSource::classifier(&classifiers, name).is_some()
        {
            continue;
        }
        match crate::klib_lowering::declared_supertypes(bodies, name) {
            Ok(Some(supertypes)) => {
                library_local.insert(
                    name,
                    std::sync::Arc::new(
                        crate::backend::BackendClassifierFact::library_local_class(supertypes),
                    ),
                );
            }
            Ok(None) => {}
            Err(error) => {
                diags.internal_error(
                    Span::new(0, 0),
                    format!(
                        "internal error: a library class this KLIB support unit names cannot be authenticated: {error:?}"
                    ),
                );
                return UnitFlow::Abort;
            }
        }
    }
    let mut support = CheckedIrFile {
        ir: unit.into_ir(),
        kind: CheckedIrUnitKind::DependencySupport,
        source: anchor.source,
        classifiers: CheckedBackendClassifiers::new(module_facts, platform)
            .with_library_local_classes(library_local),
        callables,
        klib_first_stage_inlining: false,
        klib_dependency_inline_bodies: None,
        dependency_exports: exports,
        native_plugins: symbols.native_plugins(),
        module_name: &support_module,
        program_module_name: anchor.program_module_name,
        stems: anchor.stems,
        origins: anchor.origins,
        plugins_realized: false,
        safe_call_equalities_folded: false,
    };

    // Reserve only identities this concrete unit has already proved it will publish. The
    // recursive closure may link cycles to these declarations, but never treats inventory-only
    // runtime identities as if their bodies existed.
    if published.iter().any(|(identity, _)| {
        support_state.emitted.contains_key(identity)
            || support_state.in_progress.contains_key(identity)
    }) {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: one dependency body has two support-unit owners",
        );
        return UnitFlow::Abort;
    }
    for (classifier, identity) in &materialized {
        if let Some(previous) = support_state
            .materialized_classes
            .get(classifier)
            .or_else(|| support_state.materializing_classes.get(classifier))
        {
            if previous == identity && value_classes.contains(classifier) {
                // A value class's members spread over units; each one re-reads the class an
                // earlier unit published and emits only its own members.
                continue;
            }
            let message = if previous == identity {
                "cannot materialize an imported class twice in separate dependency support units"
            } else {
                "cannot materialize equal classifier names from different KLIB producers in one target program"
            };
            diags.error(Span::new(0, 0), message);
            return UnitFlow::Abort;
        }
    }
    support_state.in_progress.extend(published.iter().cloned());
    support_state
        .materializing_classes
        .extend(materialized.iter().cloned());
    support_state.materialized_statics.extend(
        statics
            .iter()
            .map(|entry| (entry.identity.clone(), entry.field.clone())),
    );
    support_state
        .initialized_files
        .extend(initialized_files.iter().map(|(file, _)| file.clone()));

    support.ir.range_runtime = symbols.range_runtime().clone();
    if let Some(preparation) = backend.common_ir_preparation() {
        if let Err(error) = crate::compiler::backend_handoff::prepare_common_ir(
            &mut support,
            platform,
            preparation,
            symbols.coroutine_runtime(),
            symbols.enum_entries_factory(),
            dispatched_classes,
            symbols.number_runtime(),
        ) {
            release_unit_reservations(
                support_state,
                &published,
                &materialized,
                &statics,
                &initialized_files,
            );
            backend.report_common_ir_preparation_error(&error, diags);
            return UnitFlow::Abort;
        }
    }

    // A retained range declaration is represented as a checked construction while the
    // common counted-loop preparation can still consume it. Realize any remaining range
    // value through that frozen declaration before computing the executable root closure.
    if let Err(error) = crate::backend::range_constructions::realize(
        &mut support.ir,
        &support.callables,
        &target_represents_classifier,
    ) {
        release_unit_reservations(
            support_state,
            &published,
            &materialized,
            &statics,
            &initialized_files,
        );
        diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
        return UnitFlow::Abort;
    }

    // Plan this unit's classes before the units its bodies select are lowered: those read
    // the plan, and lowering this unit afterwards consumes it.
    backend.plan_dependency_unit(&mut support, state, diags);
    if diags.has_errors() {
        release_unit_reservations(
            support_state,
            &published,
            &materialized,
            &statics,
            &initialized_files,
        );
        return UnitFlow::Abort;
    }
    // A common lowering may introduce real external calls (for example, continuation
    // resumption). Close those calls through the same provider-backed walk before lowering
    // this unit. Recursion emits dependencies first and sees this unit's reserved exports as
    // exact provisional owners, not as completed class layouts.
    let nested_outputs = emit_dependencies(
        &[DependencyUse {
            file: &support,
            facts: module_facts,
            is_source: false,
        }],
        &[],
        symbols,
        backend,
        state,
        support_state,
        diags,
    );
    if diags.has_errors() {
        release_unit_reservations(
            support_state,
            &published,
            &materialized,
            &statics,
            &initialized_files,
        );
        return UnitFlow::Abort;
    }
    let initializer_requests = match crate::backend::initializer_declarations(&support) {
        Ok(requests) => requests,
        Err(reason) => {
            release_unit_reservations(
                support_state,
                &published,
                &materialized,
                &statics,
                &initialized_files,
            );
            diags.internal_error(Span::new(0, 0), format!("internal error: {reason}"));
            return UnitFlow::Abort;
        }
    };
    let phase_clock = crate::trace::Stopwatch::start();
    let outputs =
        crate::compiler::target_emission::lower_checked_file(backend, support, state, diags);
    crate::trace_compiler!(
        "phase",
        "  code generation of the dependency unit {:?}",
        phase_clock.elapsed()
    );
    if diags.has_errors() {
        release_unit_reservations(
            support_state,
            &published,
            &materialized,
            &statics,
            &initialized_files,
        );
        return UnitFlow::Abort;
    }
    for (identity, realization) in published {
        support_state.in_progress.remove(&identity);
        // An initializer the backend did not emit is not published.
        let emitted = match &realization {
            PublishedDependency::ConstructorInitializer(class) => initializer_requests
                .iter()
                .find(|declaration| {
                    declaration.constructor == identity && &declaration.class == class
                })
                .is_some_and(|declaration| {
                    backend.emitted_constructor_initializer(state, declaration)
                }),
            _ => true,
        };
        if emitted {
            support_state.emitted.insert(identity, realization);
        }
    }
    for (classifier, identity) in materialized {
        support_state.materializing_classes.remove(&classifier);
        support_state
            .materialized_classes
            .insert(classifier, identity);
    }
    UnitFlow::Emitted(nested_outputs, outputs)
}
