//! Production lowering and emission of exact selected KLIB dependency bodies.
//!
//! The semantic provider supplies one exact module-qualified body graph and its authenticated
//! intrinsic declarations. Common lowering follows serialized call identities through that graph.
//! A successfully closed unit is emitted before its source caller and publishes every transitive
//! declaration it realizes through the ordinary dependency-export registry, so target call
//! emission performs no lookup or spelling dispatch.

use crate::backend::instance_links::InstanceEntry;
use crate::backend::{
    Artifact, Backend, BackendModuleFacts, CheckedBackendCallables, CheckedBackendClassifiers,
    CheckedIrFile, CheckedIrUnitKind, DependencyExportSignatures,
};
use crate::diag::{DiagSink, Span};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, DependencySupportEntry, IrExpr};
use crate::klib_lowering::{
    DependencyBodyUnit, EmittedDependencyCallable, ExternalStaticField, KlibCalleeFacts,
    MaterializedStaticEntry,
};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::resolve::PassTwoSymbols;
use crate::types::{Ty, TyKind, TypeName};
use std::collections::VecDeque;

mod accessor_numbering;
mod class_declarations;
mod emitted_roots;

/// Exact dependency support declarations already emitted into one target program.
///
/// This state outlives independently analyzed source modules. It retains the semantic singleton
/// receiver contract selected when each declaration was emitted, but deliberately stores no opaque
/// [`ExternalCallableId`](crate::fir::ExternalCallableId): each module owns a fresh provider and
/// rebinds these exact KLIB identities to that provider's IDs before lowering an external edge.
#[derive(Default)]
pub(super) struct DependencySupportState {
    snapshot: Option<crate::libraries::DependencyBodySnapshot>,
    emitted: HashMap<KlibDependencyCallable, PublishedDependency>,
    /// Exact body declarations owned by the support unit currently being prepared. Recursive
    /// closure may link to these only after that unit has proved it owns the corresponding body.
    in_progress: HashMap<KlibDependencyCallable, PublishedDependency>,
    /// The ordinal of the next support unit. A unit's dependencies close before it is emitted,
    /// so the emitted count does not number units uniquely.
    next_support_unit: usize,
    /// One physical realization per exact logical class; equal names cannot alias producers.
    materialized_classes: HashMap<TypeName, KlibDependencyCallable>,
    /// One static per top-level property backing field, by its library and field symbol, mapped to
    /// its owner file, slot, and storage contract so later units can link to its reader/writer.
    materialized_statics:
        HashMap<(String, crate::metadata::klib_ir::KlibIrSymbol), ExternalStaticField>,
    /// Files whose top-level initialization entry was already emitted by a support unit.
    initialized_files: HashSet<(String, u32)>,
    /// The bodyless members a support unit built the entry of that fills their omitted defaults.
    default_forwarders: HashSet<KlibDependencyCallable>,
    /// Exact class owner reservations for units whose layout is being prepared but is not emitted
    /// yet. These prevent a recursive dependency from materializing the same class twice.
    materializing_classes: HashMap<TypeName, KlibDependencyCallable>,
}

#[derive(Clone)]
enum PublishedDependency {
    Body(Option<PublishedSingletonDispatch>),
    AllocatingConstructor,
    ConstructorInitializer(crate::libraries::KlibClassIdentity),
}

#[derive(Clone, Copy)]
struct PublishedSingletonDispatch {
    ty: Ty,
    classifier: TypeName,
}

impl DependencySupportState {
    pub(super) fn record_initializer(
        &mut self,
        declaration: &crate::backend::ConstructorInitializerDeclaration,
    ) {
        self.emitted
            .entry(declaration.constructor.clone())
            .or_insert_with(|| {
                PublishedDependency::ConstructorInitializer(declaration.class.clone())
            });
    }

    fn accepts_snapshot(&mut self, snapshot: &crate::libraries::DependencyBodySnapshot) -> bool {
        match &self.snapshot {
            Some(selected) => selected == snapshot,
            None => {
                self.snapshot = Some(snapshot.clone());
                true
            }
        }
    }
}

/// One checked file whose emitted uses dependency support closes over, with its module's facts.
#[derive(Clone, Copy)]
pub(super) struct DependencyUse<'s, 'a> {
    pub(super) file: &'s CheckedIrFile<'a>,
    pub(super) facts: &'s BackendModuleFacts,
    /// Whether the file is the target program's own source, rather than a unit made of library
    /// bodies: only values the program holds select the classes its boxes dispatch to.
    pub(super) is_source: bool,
}

/// Emit authenticated intrinsic support and concrete ordinary bodies selected by the emitted uses
/// of `uses`, every checked file of the target program at once. Each category closes and
/// validates independently, once across the complete target program. The support units belong to
/// the last use's module, the one every earlier module of the program precedes.
pub(super) fn emit_dependencies<B: Backend>(
    uses: &[DependencyUse<'_, '_>],
    runtime: &[&crate::libraries::ExternalCallableRealization],
    symbols: &PassTwoSymbols,
    backend: &B,
    state: &mut B::State,
    support_state: &mut DependencySupportState,
    diags: &mut DiagSink,
) -> Vec<Artifact> {
    let Some(&DependencyUse {
        file: source,
        facts: module_facts,
        ..
    }) = uses.last()
    else {
        return Vec::new();
    };
    emit_dependency_roots(
        DependencyRoots {
            uses,
            anchor: DependencyAnchor {
                module_name: source.module_name,
                program_module_name: source.program_module_name,
                source: source.source,
                stems: source.stems,
                origins: source.origins,
                facts: module_facts,
            },
            runtime,
        },
        symbols,
        backend,
        state,
        support_state,
        diags,
    )
}

/// Module facts needed to emit a support file after its source files have been consumed.
pub(super) struct DependencyAnchor<'a> {
    pub(super) module_name: &'a str,
    pub(super) program_module_name: &'a str,
    pub(super) source: crate::fir::SourceFileId,
    pub(super) stems: &'a [String],
    pub(super) origins: &'a crate::fir::OriginStore,
    pub(super) facts: &'a BackendModuleFacts,
}

pub(super) struct DependencyRoots<'a, 'ir> {
    pub(super) uses: &'a [DependencyUse<'a, 'ir>],
    pub(super) anchor: DependencyAnchor<'a>,
    pub(super) runtime: &'a [&'a crate::libraries::ExternalCallableRealization],
}

/// Emit source-selected roots, or additional exact bodies requested by the target runtime.
pub(super) fn emit_dependency_roots<B: Backend>(
    roots: DependencyRoots<'_, '_>,
    symbols: &PassTwoSymbols,
    backend: &B,
    state: &mut B::State,
    support_state: &mut DependencySupportState,
    diags: &mut DiagSink,
) -> Vec<Artifact> {
    if !backend.emits_dependency_support() {
        return Vec::new();
    }
    let DependencyRoots {
        uses,
        anchor,
        runtime,
    } = roots;
    let module_facts = anchor.facts;
    let platform = symbols.semantic_platform();
    let Some(facts) = platform.klib_dependency_body_facts() else {
        return Vec::new();
    };
    let Some(snapshot) = facts.snapshot() else {
        return Vec::new();
    };
    if !support_state.accepts_snapshot(snapshot) {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: one target emission session cannot combine different KLIB provider snapshots",
        );
        return Vec::new();
    }
    let preparation_clock = crate::trace::Stopwatch::start();
    let bodies = facts.bodies();
    let intrinsics = facts.intrinsics();
    let selected = uses
        .iter()
        .flat_map(|use_| use_.file.callables.klib_body_callables())
        .chain(runtime.iter().filter_map(|root| root.klib_body_callable()))
        .collect::<Vec<_>>();
    let accessors = match accessor_numbering::program_accessors(platform, &selected) {
        Ok(accessors) => accessors,
        Err(error) => {
            diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
            return Vec::new();
        }
    };
    let selected = match selected
        .into_iter()
        .map(|callable| accessor_numbering::program_numbered(callable, &accessors))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(selected) => selected,
        Err(error) => {
            diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
            return Vec::new();
        }
    };
    if uses
        .iter()
        .any(|use_| use_.file.callables.klib_type_hierarchy().is_none())
    {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: checked KLIB bodies have no frozen class-hierarchy facts",
        );
        return Vec::new();
    }
    let mut emitted_dependency_callables = HashSet::default();
    for use_ in uses {
        match emitted_roots::emitted_dependency_callables(use_.file) {
            Ok(callables) => emitted_dependency_callables.extend(callables),
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    let target_represents_classifier =
        |classifier| backend.represents_dependency_classifier(classifier);
    let target_leaves_member = |signature: crate::backend::DependencyCallableSignature<'_>| {
        backend.leaves_represented_member_to_library(signature)
    };
    let dispatched_classes = backend.dispatched_dependency_classes();
    // The compilation's checked graph answers for the classes every file reaches; a program of
    // several files, or with runtime exports no file selects, extends it with every selected
    // root, so its facts cover them all.
    let program_facts;
    let checked_facts = match uses {
        [only] if runtime.is_empty() => only.file.callables.klib_dependency_facts(),
        _ => {
            let mut read_objects: Vec<crate::types::TypeName> = Vec::new();
            for use_ in uses.iter().filter(|use_| use_.is_source) {
                for class in super::backend_handoff::source_read_objects(&use_.file.ir) {
                    if !read_objects.contains(&class) {
                        read_objects.push(class);
                    }
                }
            }
            program_facts =
                match crate::compiler::checked_klib_bodies::for_checked_klib_bodies_reading(
                    platform,
                    bodies,
                    selected.iter().copied(),
                    &dispatched_classes,
                    &read_objects,
                    backend
                        .common_ir_preparation()
                        .and_then(|preparation| preparation.target_calls)
                        .and_then(|calls| calls.added_constructors),
                ) {
                    Ok(facts) => facts,
                    Err(error) => {
                        diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                        return Vec::new();
                    }
                };
            &program_facts
        }
    };
    // The checker froze the selected `enumEntries` as the edge of every synthetic `entries` body;
    // a unit emits that call only for a target whose enums build `entries` by it.
    let entries_factory = backend
        .common_ir_preparation()
        .filter(|preparation| preparation.enums.builds_entries_by_factory())
        .and_then(|_| checked_facts.enum_entries_factory().cloned());
    let callees = KlibCalleeFacts::new(selected.iter().copied())
        .with_checked_dependency_facts(checked_facts)
        .with_enum_entries_factory(entries_factory.clone())
        .with_target_classifiers(&target_represents_classifier)
        .with_target_left_members(&target_leaves_member);
    let mut roots: Vec<crate::libraries::KlibBodyCallable<'_>> = Vec::new();
    for callable in selected.iter().copied().filter(|callable| {
        emitted_dependency_callables.contains(callable.identity())
            && !support_state.emitted.contains_key(callable.identity())
            && !support_state.in_progress.contains_key(callable.identity())
            && platform.is_platform_stdlib_dependency(callable.identity())
            && DependencyBodyUnit::is_scalar_root_candidate(*callable, bodies)
            && bodies.is_supported_intrinsic_root(callable.identity(), intrinsics)
    }) {
        if !roots
            .iter()
            .any(|root| root.identity() == callable.identity())
        {
            roots.push(callable);
        }
    }
    let target_realizes_intrinsic = |operation| backend.realizes_dependency_intrinsic(operation);
    let target_realizes_callable = |signature: crate::backend::DependencyCallableSignature<'_>| {
        backend.realizes_dependency_callable(signature)
    };
    let getter_classifiers = CheckedBackendClassifiers::new(module_facts, platform);
    let target_realizes_getter = |signature: crate::backend::DependencyGetterSignature<'_>| {
        // The provider's declaration of the owner says which property stores a value class.
        let owner = crate::backend::BackendClassifierSource::classifier(
            &getter_classifiers,
            signature.owner,
        );
        let value_declaration = owner
            .as_ref()
            .and_then(|fact| fact.value_declaration.as_ref())
            .filter(|declaration| &*declaration.property == signature.name);
        backend.realizes_dependency_getter(crate::backend::DependencyGetterSignature {
            value_declaration,
            ..signature
        })
    };
    let capabilities = emitted_roots::OrdinaryRootCapabilities {
        realizes_intrinsic: &target_realizes_intrinsic,
        realizes_callable: &target_realizes_callable,
        realizes_getter: &target_realizes_getter,
        represents_classifier: &target_represents_classifier,
        retains_initializer: &|selected| match support_state.emitted.get(selected.identity()) {
            Some(PublishedDependency::AllocatingConstructor) => Ok(true),
            Some(PublishedDependency::ConstructorInitializer(identity)) => {
                if selected.class_contract().is_some_and(|class| {
                    class.module == identity.module
                        && class.signature == identity.signature
                        && class.module == selected.identity().module
                        && selected.declaration_owner()
                            == Some(crate::types::SemanticCallableOwner::Classifier(
                                class.classifier,
                            ))
                }) {
                    Ok(true)
                } else {
                    Err("a retained superclass initializer changed its canonical class contract")
                }
            }
            _ => Ok(false),
        },
    };
    let mut ordinary: Vec<_> = runtime
        .iter()
        .filter_map(|root| root.klib_body_callable())
        .collect();
    for use_ in uses {
        match emitted_roots::ordinary_roots(
            platform,
            use_.file,
            bodies,
            intrinsics,
            &callees,
            &capabilities,
        ) {
            Ok(roots) => {
                for root in roots {
                    let root = match accessor_numbering::program_numbered(root, &accessors) {
                        Ok(root) => root,
                        Err(error) => {
                            diags.internal_error(
                                Span::new(0, 0),
                                format!("internal error: {error}"),
                            );
                            return Vec::new();
                        }
                    };
                    if !ordinary
                        .iter()
                        .any(|known| known.identity() == root.identity())
                    {
                        ordinary.push(root);
                    }
                }
            }
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    // Category ownership is a declaration capability, not an emission-success test. An intrinsic
    // wrapper whose unsupported body transaction declines must not be retried as an ordinary body.
    let intrinsic_roots: HashSet<_> = roots.iter().map(|root| root.identity()).collect();
    // A function, constructor or accessor a source module of this program declares and exports is
    // called, never lowered a second time from the body its own KLIB also records.
    let source_exports: HashSet<&KlibDependencyCallable> = uses
        .iter()
        .flat_map(|use_| {
            let exports = &use_.file.dependency_exports;
            exports
                .callables()
                .map(|(_, identity)| identity)
                .chain(exports.constructors().iter().map(|(_, identity)| identity))
                .chain(
                    exports
                        .constructor_declarations()
                        .iter()
                        .map(|(_, identity)| identity),
                )
                .chain(
                    exports
                        .property_accessors()
                        .iter()
                        .map(|(_, identity)| identity),
                )
        })
        .collect();
    ordinary.retain(|root| {
        let intrinsic_owned = intrinsic_roots.contains(root.identity());
        if intrinsic_owned {
            crate::trace_compiler!(
                "lower",
                "intrinsic support owns dependency root: {:?}",
                root.identity()
            );
        }
        !intrinsic_owned
            && !source_exports.contains(root.identity())
            && !support_state.emitted.contains_key(root.identity())
            && !support_state.in_progress.contains_key(root.identity())
    });
    // A class the module being compiled redeclares is that module's: the program links the
    // library's references to its signature there, so no unit materializes the library's own.
    let redeclared = module_facts
        .classifiers()
        .filter(|(classifier, _)| {
            crate::backend::BackendClassifierSource::redeclared_dependency_module(
                &getter_classifiers,
                *classifier,
            )
            .is_some()
        })
        .map(|(classifier, _)| classifier)
        .collect::<Vec<_>>();
    let mut root_objects: Vec<crate::libraries::KlibBodyClassContract> = Vec::new();
    for selected in runtime.iter().filter_map(|root| root.klib_body_callable()) {
        if let Some(class) = selected
            .class_contract()
            .filter(|class| class.declares_instances())
        {
            if !root_objects
                .iter()
                .any(|known| known.classifier == class.classifier)
            {
                root_objects.push(class.clone());
            }
        }
    }
    for use_ in uses {
        match emitted_roots::ordinary_root_objects(
            platform,
            use_.file,
            bodies,
            &callees,
            &target_represents_classifier,
        ) {
            Ok(objects) => {
                for object in objects {
                    if !root_objects
                        .iter()
                        .any(|known| known.classifier == object.classifier)
                    {
                        root_objects.push(object);
                    }
                }
            }
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    let root_objects = root_objects
        .into_iter()
        .filter(|object| {
            // An object a source module of this program declares is that module's one instance,
            // read through its exports rather than materialized again from its own KLIB.
            !uses
                .iter()
                .any(|use_| use_.file.ir.class_id_by_name(object.classifier).is_some())
                && !redeclared.contains(&object.classifier)
                && !support_state
                    .materialized_classes
                    .contains_key(&object.classifier)
                && !support_state
                    .materializing_classes
                    .contains_key(&object.classifier)
        })
        .collect::<Vec<_>>();
    let mut boxed_arrays: Vec<crate::types::TypeName> = Vec::new();
    if backend.boxes_array_value_classes_by_overrides() {
        for use_ in uses.iter().filter(|use_| use_.is_source) {
            for class in super::backend_handoff::source_read_objects(&use_.file.ir)
                .into_iter()
                .filter(|&class| {
                    platform
                        .klib_body_class_contract(class)
                        .is_some_and(|contract| contract.is_array_value_class())
                })
            {
                if !boxed_arrays.contains(&class) {
                    boxed_arrays.push(class);
                }
            }
        }
    }
    // The unit selects an unsigned array class the source holds a value of by its primary
    // constructor, which materializes the class its overrides are emitted with.
    let array_constructors: Vec<_> = boxed_arrays
        .iter()
        .filter_map(|&class| emitted_roots::array_class_primary_constructor(platform, class))
        .collect();
    for (_, realization) in &array_constructors {
        if let Some(root) = realization.klib_body_callable() {
            if !ordinary
                .iter()
                .any(|known| known.identity() == root.identity())
            {
                ordinary.push(root);
            }
        }
    }
    // The constructors the target's rewrites build for the calls the library bodies make. A unit
    // roots them once a body it reaches makes such a call, so each is cut with its superclasses.
    let target_added_constructors = backend
        .common_ir_preparation()
        .and_then(|preparation| preparation.target_calls)
        .and_then(|calls| calls.added_constructors);
    let added_constructors: Vec<_> = target_added_constructors
        .map(|added| {
            let projection_list = super::backend_handoff::projection_list(platform);
            (added.constructors)(projection_list.as_ref())
                .into_iter()
                .filter_map(|constructor| platform.external_callable(constructor))
                .collect()
        })
        .unwrap_or_default();
    let mut dispatched_calls = HashSet::default();
    for use_ in uses {
        match emitted_roots::dispatched_source_calls(use_.file) {
            Ok(calls) => dispatched_calls.extend(calls),
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    let mut source_typed_calls = Vec::new();
    for use_ in uses {
        match emitted_roots::source_typed_calls(use_.file) {
            Ok(calls) => source_typed_calls.extend(calls),
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    // A bodyless member a source call leaves arguments out of is reached through the entry of a
    // forwarder the unit builds from the defaults its KLIB declares.
    let mut omitted_members: Vec<KlibDependencyCallable> = Vec::new();
    for use_ in uses {
        match emitted_roots::omitted_default_members(use_.file) {
            Ok(members) => {
                for member in members {
                    if !omitted_members.contains(&member) {
                        omitted_members.push(member);
                    }
                }
            }
            Err(error) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return Vec::new();
            }
        }
    }
    // What the target reads for the classes a `typeOf` call is bound to.
    let target_bound_objects = backend
        .common_ir_preparation()
        .and_then(|preparation| preparation.target_calls)
        .and_then(|calls| calls.bound_objects);
    let bound_objects_of = |classes: &[crate::types::TypeName]| {
        target_bound_objects
            .map(|bound| bound(&getter_classifiers, classes))
            .unwrap_or_default()
    };
    crate::trace_compiler!(
        "phase",
        "  choose the dependency roots {:?}",
        preparation_clock.elapsed()
    );
    let mut artifacts = Vec::new();
    for (requires_intrinsic_link, mut roots) in [(true, roots), (false, ordinary)] {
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
                &source_typed_calls,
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
            root_objects
                .iter()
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
            &boxed_arrays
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
        if roots.is_empty()
            && root_objects.is_empty()
            && boxed_arrays.is_empty()
            && forwarded_members.is_empty()
        {
            continue;
        }
        let Some(mut externals) = rebound_externals(
            platform,
            &support_state.emitted,
            &support_state.in_progress,
            diags,
        ) else {
            return Vec::new();
        };
        // An enum or object an earlier unit materialized, or one an enclosing unit is
        // materializing, keeps its one set of constants, or its one instance, there; this unit
        // reads them through that unit's exports.
        let program = program_redeclarations(uses, redeclared.iter().copied());
        let mut unit = DependencyBodyUnit::reading_realized_classes(
            support_state
                .materialized_classes
                .keys()
                .chain(support_state.materializing_classes.keys())
                .copied()
                .chain(redeclared.iter().copied()),
            symbols.reference(),
        )
        .linking_program_redeclarations(program)
        .presetting_constant_statics(backend.presets_constant_top_level_initializers())
        .adding_members_to_realized_classes(backend.adds_members_to_realized_classes())
        .reading_external_statics(support_state.materialized_statics.clone())
        .with_initialized_files(support_state.initialized_files.clone());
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
                    dispatched_calls: &dispatched_calls,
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
                    return Vec::new();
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
                &source_typed_calls,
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
                    emitted_roots::reads_rewritten_call(platform, bodies, &reached, &added.rewrites)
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
        let delegation_chains = roots
            .iter()
            .filter(|root| root.kind() == crate::libraries::ExternalCallableKind::Constructor)
            .flat_map(|root| {
                emitted_roots::superclass_realizations(platform, bodies, root.identity())
            })
            .collect::<Vec<_>>();
        let callees = KlibCalleeFacts::with_reference_declarations(
            selected.iter().copied(),
            declarations.iter().filter_map(|(target, declaration)| {
                declaration
                    .klib_body_callable()
                    .map(|callable| (*target, callable))
            }),
        )
        .with_checked_dependency_facts(checked_facts)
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
        let callees = emitted_roots::with_realized_declarations(callees, &delegation_chains);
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
            return Vec::new();
        }
        let phase_clock = crate::trace::Stopwatch::start();
        for callable in roots {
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
                return Vec::new();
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
                    return Vec::new();
                }
            }
        }
        for object in root_objects {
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
                return Vec::new();
            }
        }
        crate::trace_compiler!(
            "phase",
            "  lower the dependency bodies to common IR {:?}",
            phase_clock.elapsed()
        );
        if unit.callable_functions().next().is_none()
            && unit.initializing_constructors().next().is_none()
            && forwarders.is_empty()
        {
            continue;
        }
        if requires_intrinsic_link && !links_emitted_support(unit.ir(), &externals) {
            diags.internal_error(
            Span::new(0, 0),
            "internal error: authenticated KLIB intrinsic roots lowered without an exact intrinsic or emitted-support edge",
        );
            return Vec::new();
        }
        if let Err(error) = unit.ir().validate_determined_types() {
            diags.internal_error(
                Span::new(0, 0),
                format!("internal error: dependency bodies have an undetermined type: {error:?}"),
            );
            return Vec::new();
        }
        if let Err(error) = unit.ir().validate_semantic_contracts() {
            diags.internal_error(
                Span::new(0, 0),
                format!("internal error: dependency bodies violate common IR contracts: {error:?}"),
            );
            return Vec::new();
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
                return Vec::new();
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
                return Vec::new();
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
            return Vec::new();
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
            return Vec::new();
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
            return Vec::new();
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
                            && bodies
                                .singleton_initialization_is_inert(&identity.module, classifier)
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
                return Vec::new();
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
                return Vec::new();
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
                return Vec::new();
            };
            if realization.dependency_callable.as_ref() != Some(identity) {
                diags.internal_error(
                    Span::new(0, 0),
                    "internal error: a KLIB dependency body realization changed its exact identity",
                );
                return Vec::new();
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
                    return Vec::new();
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
                    return Vec::new();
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
                return Vec::new();
            };
            if realization.dependency_callable.as_ref() != Some(identity)
                || realization.kind != crate::libraries::ExternalCallableKind::Constructor
            {
                diags.internal_error(
                    Span::new(0, 0),
                    "internal error: an allocating constructor changed its provider role",
                );
                return Vec::new();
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
            return Vec::new();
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
                return Vec::new();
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
                return Vec::new();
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
                return Vec::new();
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
                return Vec::new();
            }
        }
        if let Err(error) = super::backend_handoff::record_checked_klib_dependency_facts(
            &mut callables,
            platform,
            &dispatched_classes,
            &[],
            backend
                .common_ir_preparation()
                .and_then(|preparation| preparation.target_calls)
                .and_then(|calls| calls.added_constructors),
        ) {
            diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
            return Vec::new();
        }
        if let Err(identity) = super::builtin_implementations::record_checked(
            &mut callables,
            unit.ir(),
            symbols.number_runtime(),
            crate::resolve::RepresentedOverrides::new(platform, &dispatched_classes),
        ) {
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: checked KLIB IR has no builtin implementation facts for external member {identity:?}"
                ),
            );
            return Vec::new();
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
                    return Vec::new();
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
            return Vec::new();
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
                return Vec::new();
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
            if let Err(error) = super::backend_handoff::prepare_common_ir(
                &mut support,
                platform,
                preparation,
                symbols.coroutine_runtime(),
                symbols.enum_entries_factory(),
                &dispatched_classes,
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
                return Vec::new();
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
            return Vec::new();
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
            return Vec::new();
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
            return Vec::new();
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
                return Vec::new();
            }
        };
        let phase_clock = crate::trace::Stopwatch::start();
        let outputs = super::target_emission::lower_checked_file(backend, support, state, diags);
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
            return Vec::new();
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
        artifacts.extend(nested_outputs);
        artifacts.extend(outputs);
    }
    artifacts
}

fn release_unit_reservations(
    support_state: &mut DependencySupportState,
    published: &[(KlibDependencyCallable, PublishedDependency)],
    materialized: &[(TypeName, KlibDependencyCallable)],
    statics: &[MaterializedStaticEntry],
    initialized_files: &[((String, u32), crate::ir::FunId)],
) {
    for (identity, _) in published {
        support_state.in_progress.remove(identity);
    }
    for (classifier, _) in materialized {
        support_state.materializing_classes.remove(classifier);
    }
    for entry in statics {
        support_state.materialized_statics.remove(&entry.identity);
    }
    for (file, _) in initialized_files {
        support_state.initialized_files.remove(file);
    }
}

/// The classes of the module being compiled that redeclare a library's class, `redeclared`, with
/// the members its files declare of them, which a library body's signatures name.
fn program_redeclarations(
    uses: &[DependencyUse<'_, '_>],
    redeclared: impl IntoIterator<Item = crate::types::TypeName>,
) -> crate::klib_lowering::ProgramRedeclarations {
    let mut program = crate::klib_lowering::ProgramRedeclarations::new(redeclared);
    for use_ in uses {
        program.add_declared_members(&use_.file.ir);
    }
    program
}

fn rebound_externals(
    platform: &dyn crate::libraries::SemanticPlatform,
    emitted: &HashMap<KlibDependencyCallable, PublishedDependency>,
    in_progress: &HashMap<KlibDependencyCallable, PublishedDependency>,
    diags: &mut DiagSink,
) -> Option<HashMap<KlibDependencyCallable, EmittedDependencyCallable>> {
    let mut rebound =
        HashMap::with_capacity_and_hasher(emitted.len() + in_progress.len(), Default::default());
    for (identity, published) in emitted.iter().chain(in_progress) {
        let Some((external, realization)) = platform.external_callable_by_dependency(identity)
        else {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: an emitted KLIB support identity is absent from the current module provider",
            );
            return None;
        };
        if realization.dependency_callable.as_ref() != Some(identity) {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: the current module provider rebound a different KLIB support identity",
            );
            return None;
        }
        let constructor = realization.kind == crate::libraries::ExternalCallableKind::Constructor;
        let rebound_callable = match published {
            PublishedDependency::AllocatingConstructor if constructor => {
                EmittedDependencyCallable::allocating_constructor(external)
            }
            PublishedDependency::ConstructorInitializer(class_identity) if constructor => {
                let Some(crate::types::SemanticCallableOwner::Classifier(owner)) =
                    realization.declaration_owner
                else {
                    diags.internal_error(
                        Span::new(0, 0),
                        "internal error: an emitted initializer lost its declaring classifier",
                    );
                    return None;
                };
                if !realization
                    .klib_body_class_contract
                    .as_ref()
                    .is_some_and(|contract| {
                        contract.matches_owner(&identity.module, owner)
                            && contract.module == class_identity.module
                            && contract.signature == class_identity.signature
                    })
                {
                    diags.internal_error(Span::new(0, 0), "internal error: an emitted initializer changed its authenticated class contract");
                    return None;
                }
                EmittedDependencyCallable::constructor_initializer(external)
            }
            PublishedDependency::Body(singleton_dispatch) if !constructor => {
                EmittedDependencyCallable::new(
                    external,
                    singleton_dispatch.map(|dispatch| dispatch.ty),
                    singleton_dispatch.map(|dispatch| dispatch.classifier),
                )
            }
            _ => {
                diags.internal_error(Span::new(0, 0), "internal error: the current module provider changed an emitted dependency role");
                return None;
            }
        };
        rebound.insert(identity.clone(), rebound_callable);
    }
    Some(rebound)
}

/// Common-operation and target-external capabilities of the same dependency emission unit.
struct DependencyLeafCapabilities<'a> {
    unit: &'a DependencyBodyUnit,
    callees: &'a KlibCalleeFacts<'a>,
    target_realizes_bodyless: bool,
    /// The target imports an `@WasmImport` declaration from its host.
    target_imports_wasm_functions: bool,
    target_imports_js_externals: bool,
    target_realizes_intrinsic: &'a dyn Fn(crate::libraries::CompilerIntrinsic) -> bool,
    target_realizes_callable: &'a dyn Fn(crate::libraries::DependencyCallableSignature<'_>) -> bool,
    target_realizes_getter: &'a dyn Fn(crate::backend::DependencyGetterSignature<'_>) -> bool,
    target_represents_classifier: &'a dyn Fn(crate::types::TypeName) -> bool,
    /// The target dispatches a boxed unsigned array to its class's overrides.
    target_boxes_arrays_by_overrides: bool,
}

impl DependencyLeafCapabilities<'_> {
    fn folds_common_builtin(&self, identity: &KlibDependencyCallable) -> bool {
        self.unit.folds_common_builtin(identity, self.callees)
    }
}

/// What a unit reaches: the members whose bodies are walked for leaves, and the declaration edges
/// the unit calls without walking a body of its own.
struct BodylessReach {
    walked_from: Vec<KlibDependencyCallable>,
    edges: Vec<KlibDependencyCallable>,
}

/// Prepare exact provider handles only for declaration edges actual lowering will retain.
/// A missing provider realization is an inconsistency, never permission to search or fold.
fn prepare_bodyless_externals(
    platform: &dyn crate::libraries::SemanticPlatform,
    bodies: &crate::klib_libraries::KlibDeclarationBodies,
    intrinsics: &crate::klib_libraries::KlibIntrinsicFacts,
    reached: BodylessReach,
    capabilities: &DependencyLeafCapabilities<'_>,
    externals: &mut HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
    diags: &mut DiagSink,
) -> bool {
    let BodylessReach { walked_from, edges } = reached;
    let mut prep = BodylessExternalPreparation {
        platform,
        bodies,
        intrinsics,
        capabilities,
        externals,
        pending: walked_from.into_iter().collect::<VecDeque<_>>(),
        diags,
    };
    // An object a body reads is materialized with the members its initialization reaches.
    match emitted_roots::read_class_initializations(platform, bodies, capabilities.callees) {
        Ok(edges) => {
            for edge in edges {
                if !prep.prepare_edge(edge) {
                    return false;
                }
            }
        }
        Err(error) => {
            prep.diags
                .internal_error(Span::new(0, 0), format!("internal error: {error}"));
            return false;
        }
    }
    for edge in edges {
        if !prep.prepare_edge(edge) {
            return false;
        }
    }
    let mut visited = HashSet::default();
    while let Some(identity) = prep.pending.pop_front() {
        if !visited.insert(identity.clone()) {
            continue;
        }
        // A function the host realizes as JavaScript has no emitted body whose callees need
        // preparing, whatever its serialized body calls.
        if capabilities.callees.js_external(&identity).is_some() {
            continue;
        }
        if let Some(target) = prep
            .externals
            .get(&identity)
            .and_then(|external| external.constructor_initializer_target())
        {
            let realization = platform.external_callable(target);
            let Some(declaration) = realization
                .as_ref()
                .and_then(|realization| realization.klib_body_callable())
                .filter(|declaration| declaration.identity() == &identity)
            else {
                prep.diags.error(
                    Span::new(0, 0),
                    "an emitted initializer lost its exact provider",
                );
                return false;
            };
            // A later support closure may reach this initializer without selecting its
            // declaration in source. The retained target authenticates that exact declaration.
            match capabilities
                .callees
                .with_declaration(declaration)
                .authenticates_retained_constructor(&identity, bodies)
            {
                Ok(true) => continue,
                Ok(false) => {
                    prep.diags.error(
                        Span::new(0, 0),
                        "an emitted initializer lost its constructor declaration",
                    );
                    return false;
                }
                Err(reason) => {
                    prep.diags.error(
                        Span::new(0, 0),
                        format!("invalid retained KLIB constructor declaration: {reason:?}"),
                    );
                    return false;
                }
            }
        }
        // A target-owned constructor is normally a declaration edge. Its exact serialized
        // expansion, when admitted, still has the outgoing edges of its delegated allocation
        // and post-delegation statements.
        let constructor_realization = bodies
            .function(&identity)
            .filter(|(_, function)| {
                matches!(
                    function.base.symbol.kind,
                    crate::metadata::klib_ir::KlibIrSymbolKind::Constructor
                )
            })
            .and_then(|_| platform.external_callable_by_dependency(&identity))
            .map(|(_, realization)| realization);
        let represented_constructor = constructor_realization
            .as_ref()
            .and_then(|realization| realization.klib_body_callable())
            .filter(|selected| {
                selected.kind() == crate::libraries::ExternalCallableKind::Constructor
                    && selected.class_contract().is_some_and(|class| {
                        (capabilities.target_represents_classifier)(class.classifier)
                    })
            });
        if represented_constructor.is_some_and(|selected| selected.identity() != &identity) {
            prep.diags.error(
                Span::new(0, 0),
                "an emitted initializer lost its exact provider",
            );
            return false;
        }
        let constructor = match capabilities
            .callees
            .authenticates_constructor(&identity, bodies)
        {
            Ok(constructor) => constructor,
            Err(reason) => {
                prep.diags.error(
                    Span::new(0, 0),
                    format!("invalid KLIB constructor declaration: {reason:?}"),
                );
                return false;
            }
        };
        let edges = if let Some(declaration) = represented_constructor {
            // Edges discovered in an emitted body may reach a constructor not selected in
            // source. Authenticate its exact provider before walking its serialized initializer.
            match capabilities
                .callees
                .with_declaration(declaration)
                .target_class_constructor_callees(&identity, bodies)
            {
                Ok(Some(edges)) => edges,
                Ok(None) => continue,
                Err(reason) => {
                    prep.diags.error(
                        Span::new(0, 0),
                        format!("invalid KLIB class initialization: {reason:?}"),
                    );
                    return false;
                }
            }
        } else if constructor {
            match capabilities
                .callees
                .constructor_initialization_callees(&identity, bodies)
                .and_then(|edges| match edges {
                    Some(edges) => Ok(Some(edges)),
                    // A class the target lays out runs this constructor's own statements at
                    // each caller, as the closure walks them.
                    None => capabilities
                        .callees
                        .target_class_constructor_callees(&identity, bodies),
                }) {
                Ok(edges) => edges.unwrap_or_default(),
                Err(reason) => {
                    prep.diags.error(
                        Span::new(0, 0),
                        format!("invalid KLIB class initialization: {reason:?}"),
                    );
                    return false;
                }
            }
        } else {
            let emitted = match crate::klib_lowering::emitted_body(bodies, &identity) {
                Ok(emitted) => emitted,
                Err(reason) => {
                    prep.diags.internal_error(
                        Span::new(0, 0),
                        format!("internal error: invalid KLIB body {identity:?}: {reason}"),
                    );
                    return false;
                }
            };
            // A local class's superclass delegation links its constructor in the delegation
            // role, which this walk decides as the unit's linker does.
            for delegation in &emitted.superclass_delegations {
                if let Err(reason) = capabilities
                    .callees
                    .check_superclass_delegation(delegation, bodies)
                {
                    prep.diags.error(
                        Span::new(0, 0),
                        format!("invalid KLIB superclass delegation: {reason:?}"),
                    );
                    return false;
                }
            }
            // A constructor of a class private to its library delegates through constructors no
            // call of its body names; each is an edge, so it is authenticated and given its
            // external like any other.
            let mut callables = emitted.callables.clone();
            callables.extend(crate::klib_lowering::delegated_constructor_chain(
                bodies, &identity,
            ));
            callables
        };
        let mut edges = edges;
        // The objects the body reads are materialized with the members dispatch reaches on them.
        match emitted_roots::read_object_initializations(
            platform,
            bodies,
            capabilities.callees,
            &identity,
            constructor && represented_constructor.is_none(),
        ) {
            Ok(initializations) => edges.extend(initializations),
            Err(error) => {
                prep.diags
                    .internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return false;
            }
        }
        // A member of a materialized class is lowered with the class its constructors create.
        match emitted_roots::member_class_constructors(
            platform,
            bodies,
            capabilities.callees,
            &identity,
        ) {
            Ok(constructors) => prep.pending.extend(constructors),
            Err(error) => {
                prep.diags
                    .internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return false;
            }
        }
        // A member of a materialized object is lowered with the object its initialization
        // creates, whose edges no constructor declaration carries.
        match emitted_roots::member_object_initialization(
            platform,
            bodies,
            capabilities.callees,
            &identity,
        ) {
            Ok(Some(initialization)) => edges.extend(initialization),
            Ok(None) => {}
            Err(error) => {
                prep.diags
                    .internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return false;
            }
        }
        for callee in edges {
            // A member of a class private to its library is lowered with the constructors of that
            // class, which no call names and no provider publishes.
            let constructors = crate::klib_lowering::declaring_class_constructors(bodies, &callee);
            prep.pending
                .extend(constructors.into_iter().filter(|constructor| {
                    platform
                        .external_callable_by_dependency(constructor)
                        .is_none()
                }));
            if !prep.prepare_edge(callee) {
                return false;
            }
        }
    }
    true
}

struct BodylessExternalPreparation<'a, 'u> {
    platform: &'a dyn crate::libraries::SemanticPlatform,
    bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
    intrinsics: &'a crate::klib_libraries::KlibIntrinsicFacts,
    capabilities: &'a DependencyLeafCapabilities<'u>,
    externals: &'a mut HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
    pending: VecDeque<KlibDependencyCallable>,
    diags: &'a mut DiagSink,
}

impl BodylessExternalPreparation<'_, '_> {
    fn prepare_edge(&mut self, callee: KlibDependencyCallable) -> bool {
        if self.externals.contains_key(&callee)
            || self.capabilities.callees.js_external(&callee).is_some()
        {
            return true;
        }
        match self
            .capabilities
            .callees
            .authenticates_constructor(&callee, self.bodies)
        {
            Ok(true) => {
                let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                    return false;
                };
                self.externals.insert(
                    callee.clone(),
                    EmittedDependencyCallable::constructor(external.target()),
                );
                self.pending.push_back(callee);
                return true;
            }
            Ok(false) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid KLIB constructor declaration: {reason:?}"),
                );
                return false;
            }
        }
        if self.capabilities.folds_common_builtin(&callee) {
            return true;
        }
        match self
            .capabilities
            .callees
            .common_primitive(&callee, self.bodies)
        {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid common KLIB primitive: {reason:?}"),
                );
                return false;
            }
        }
        match self.capabilities.callees.continuation_intrinsic(&callee) {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid KLIB continuation intrinsic: {reason:?}"),
                );
                return false;
            }
        }
        match self.capabilities.callees.coroutine_context(&callee) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid KLIB coroutine context intrinsic: {reason:?}"),
                );
                return false;
            }
        }
        match self.capabilities.callees.target_intrinsic(
            &callee,
            self.bodies,
            self.capabilities.target_realizes_intrinsic,
        ) {
            Ok(Some(operation)) => {
                let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                    return false;
                };
                self.externals.insert(
                    callee,
                    EmittedDependencyCallable::target_realization(external.target(), operation),
                );
                return true;
            }
            Ok(None) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid target KLIB declaration: {reason:?}"),
                );
                return false;
            }
        }
        match self.capabilities.callees.target_callable(
            &callee,
            self.bodies,
            self.capabilities.target_realizes_callable,
        ) {
            Ok(true) => {
                let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                    return false;
                };
                self.externals.insert(
                    callee,
                    EmittedDependencyCallable::target_callable(external.target()),
                );
                return true;
            }
            Ok(false) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid target KLIB declaration: {reason:?}"),
                );
                return false;
            }
        }
        if self.intrinsics.get(&callee).is_some() {
            // An authenticated intrinsic retains its existing provider-handle realization.
            let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                return false;
            };
            self.externals.insert(callee, external);
            return true;
        }
        match self.capabilities.callees.target_getter(
            &callee,
            self.bodies,
            self.capabilities.target_realizes_getter,
        ) {
            Ok(true) => {
                let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                    return false;
                };
                self.externals.insert(
                    callee,
                    EmittedDependencyCallable::property_getter(external.target()),
                );
                return true;
            }
            Ok(false) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid target KLIB getter: {reason:?}"),
                );
                return false;
            }
        }
        // A final member of a class the target lays out is emitted from its body, as the
        // closure froze it, so a body calls the function the unit lowers.
        if emitted_roots::is_emitted_represented_member(self.platform, self.bodies, &callee) {
            self.pending.push_back(callee);
            return true;
        }
        match self
            .capabilities
            .callees
            .target_member(&callee, self.capabilities.target_represents_classifier)
        {
            // A member function the closure froze no call edge for is one this target does
            // not realize outside its emitted bodies; lowering declines its call. The closure
            // freezes no edge for an accessor: a body reads the property through the accessor's
            // exported contract, as a source read of it does (`String.length`).
            Ok(true)
                if self.capabilities.callees.member_edge(&callee).is_none()
                    && !matches!(callee.declaration, KlibDeclarationSignature::Accessor(_)) =>
            {
                return true;
            }
            Ok(true) => {
                let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                    return false;
                };
                self.externals.insert(
                    callee,
                    EmittedDependencyCallable::target_member(external.target()),
                );
                return true;
            }
            Ok(false) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid target KLIB member: {reason:?}"),
                );
                return false;
            }
        }
        match emitted_roots::is_external_member(
            self.platform,
            self.bodies,
            self.capabilities.callees,
            &callee,
        ) {
            // A released interface default supplies a body for a class or a qualified
            // super call, even though its interface has no materialized storage.
            Ok(true) if self.capabilities.callees.is_object_default(&callee) => {
                self.pending.push_back(callee);
                return true;
            }
            // A target realizing bodyless declarations realizes an abstract member of a class
            // no unit materializes from its provider handle, as it does any bodyless leaf. On
            // every target, an abstract member that dispatches on its receiver is called
            // through its provider handle, as a source call of it is.
            Ok(true)
                if self.bodies.function_has_body(&callee) == Some(false)
                    && (self.capabilities.target_realizes_bodyless
                        || dispatches_to_an_override(self.platform, &callee)) => {}
            Ok(true) => return true,
            Ok(false) => {}
            Err(error) => {
                self.diags
                    .internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return false;
            }
        }
        let Some(has_body) = self.bodies.function_has_body(&callee) else {
            return true;
        };
        if has_body {
            self.pending.push_back(callee);
            return true;
        }
        // An abstract member of a class the unit materializes is a slot of its dispatch
        // table, which every call of it dispatches through.
        match emitted_roots::member_class_constructors(
            self.platform,
            self.bodies,
            self.capabilities.callees,
            &callee,
        ) {
            Ok(constructors)
                if !constructors.is_empty()
                    && self.bodies.function(&callee).is_some_and(|(_, function)| {
                        crate::metadata::semantic::declaration_modality(function.base.flags)
                            == crate::metadata::semantic::KotlinModality::Abstract
                    }) =>
            {
                return true;
            }
            Ok(_) => {}
            Err(error) => {
                self.diags
                    .internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return false;
            }
        }
        // An abstract member of a non-public interface of its own library, or of a class private to
        // its library file, has no provider declaration: the unit lowers that classifier whole, so
        // the member is a slot of its dispatch table, which every call of it dispatches through. A
        // private function the provider publishes (storage a target lays out itself, or an external
        // its runtime implements) is that declaration instead; a constructor is always the unit's.
        if (self.bodies.is_library_private(&callee)
            && self.bodies.is_lowered_by_the_unit(
                &callee,
                self.platform
                    .external_callable_by_dependency(&callee)
                    .is_some(),
            ))
            || self.bodies.is_abstract_member_of_local_class(&callee)
        {
            return true;
        }
        // An abstract member has no body on any target: a call of it dispatches through its
        // receiver to the override the receiver's class supplies, as a source call does.
        if dispatches_to_an_override(self.platform, &callee) {
            let Some(external) = provider_external(self.platform, &callee, self.diags) else {
                return false;
            };
            self.externals.insert(callee, external);
            return true;
        }
        // An `@WasmImport` declaration is the host's: the unit declares it without a body
        // and the target imports it.
        if self.capabilities.target_imports_wasm_functions
            && self
                .bodies
                .function(&callee)
                .is_some_and(|(arena, function)| {
                    crate::klib_libraries::wasm_import(arena, function).is_some()
                })
        {
            return true;
        }
        if !self.capabilities.target_realizes_bodyless {
            self.diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: the target cannot realize a bodyless KLIB support dependency: {callee:?}"
                ),
            );
            return false;
        }
        let Some(external) = provider_external(self.platform, &callee, self.diags) else {
            return false;
        };
        self.externals.insert(callee, external);
        true
    }
}

/// Whether the provider declares `callee` an abstract member that dispatches on its receiver.
fn dispatches_to_an_override(
    platform: &dyn crate::libraries::SemanticPlatform,
    callee: &KlibDependencyCallable,
) -> bool {
    platform
        .external_callable_by_dependency(callee)
        .is_some_and(|(_, realization)| {
            realization.kind == crate::libraries::ExternalCallableKind::Member
                && realization.callable.member_realization
                    == crate::libraries::MemberRealization::Dispatch
                && realization.callable.compiler_intrinsic.is_none()
                && realization
                    .klib_body_declaration_modifiers
                    .is_some_and(|modifiers| modifiers.declares_abstract_implementation())
        })
}

/// The provider's opaque handle for a reachable declaration support code calls without a body of
/// its own. A missing or rebound realization is an inconsistency, never a reason to search.
fn provider_external(
    platform: &dyn crate::libraries::SemanticPlatform,
    callee: &KlibDependencyCallable,
    diags: &mut DiagSink,
) -> Option<EmittedDependencyCallable> {
    let Some((external, realization)) = platform.external_callable_by_dependency(callee) else {
        crate::trace_compiler!("lower", "missing exact bodyless KLIB provider: {callee:?}");
        diags.internal_error(
            Span::new(0, 0),
            "internal error: a bodyless KLIB dependency has no exact provider realization",
        );
        return None;
    };
    if realization.dependency_callable.as_ref() != Some(callee) {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: a bodyless KLIB dependency realization changed its exact identity",
        );
        return None;
    }
    Some(EmittedDependencyCallable::provider_leaf(external))
}

fn links_emitted_support(
    ir: &crate::ir::IrFile,
    emitted: &HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
) -> bool {
    ir.exprs.iter().any(|expression| {
        let IrExpr::Call {
            callee: call_callee,
            ..
        } = expression
        else {
            return false;
        };
        let Callee::External { target, .. } = &**call_callee else {
            return false;
        };
        emitted.values().any(|emitted| emitted.target() == *target)
    })
}

#[cfg(test)]
mod tests {
    use super::DependencySupportState;
    use crate::libraries::{
        DependencyBodyProviderRole, DependencyBodyProviderSnapshot, DependencyBodySnapshot,
    };

    fn provider(
        archive: &str,
        module: &str,
        compiler_version: &str,
        role: DependencyBodyProviderRole,
    ) -> DependencyBodyProviderSnapshot {
        DependencyBodyProviderSnapshot::new(
            archive.into(),
            module,
            Some("2.4.0"),
            Some(compiler_version),
            Some("2.4.0"),
            [compiler_version.as_bytes()[0]; 32],
            role,
        )
    }

    #[test]
    fn one_target_session_rejects_a_different_klib_provider_snapshot() {
        let first = DependencyBodySnapshot::new(vec![provider(
            "/toolchain/stdlib",
            "stdlib",
            "2.4.10",
            DependencyBodyProviderRole::PlatformWasm,
        )]);
        let same_inputs_another_compilation = first.clone();
        let independently_opened_inputs = DependencyBodySnapshot::new(vec![provider(
            "/toolchain/stdlib",
            "stdlib",
            "2.4.20",
            DependencyBodyProviderRole::PlatformWasm,
        )]);
        let mut state = DependencySupportState::default();

        assert!(state.accepts_snapshot(&first));
        assert!(state.accepts_snapshot(&same_inputs_another_compilation));
        assert!(!state.accepts_snapshot(&independently_opened_inputs));
        assert!(state.accepts_snapshot(&first));
    }

    #[test]
    fn a_target_session_binds_every_transitive_body_provider_independent_of_input_order() {
        let stdlib = provider(
            "/toolchain/stdlib",
            "stdlib",
            "2.4.20",
            DependencyBodyProviderRole::PlatformWasm,
        );
        let dependency = provider(
            "/toolchain/dependency",
            "dependency",
            "2.4.20",
            DependencyBodyProviderRole::Dependency,
        );
        let first = DependencyBodySnapshot::new(vec![stdlib.clone(), dependency.clone()]);
        let reverse_input_order = DependencyBodySnapshot::new(vec![dependency, stdlib.clone()]);
        let changed_dependency = DependencyBodySnapshot::new(vec![
            stdlib,
            provider(
                "/toolchain/dependency",
                "dependency",
                "2.4.21",
                DependencyBodyProviderRole::Dependency,
            ),
        ]);
        let mut state = DependencySupportState::default();

        assert!(state.accepts_snapshot(&first));
        assert!(state.accepts_snapshot(&reverse_input_order));
        assert!(!state.accepts_snapshot(&changed_dependency));
    }
}
