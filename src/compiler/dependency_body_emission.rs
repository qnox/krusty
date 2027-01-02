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
mod support_unit;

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
    let inputs = support_unit::UnitInputs {
        symbols,
        backend,
        platform,
        bodies,
        intrinsics,
        anchor: &anchor,
        uses,
        module_facts,
        selected: &selected,
        callees: &callees,
        dispatched_classes: &dispatched_classes,
        dispatched_calls: &dispatched_calls,
        source_typed_calls: &source_typed_calls,
        redeclared: &redeclared,
        root_objects: &root_objects,
        boxed_arrays: &boxed_arrays,
        omitted_members: &omitted_members,
        source_exports: &source_exports,
        entries_factory: &entries_factory,
        checked_facts,
        facts: &facts,
        target_represents_classifier: &target_represents_classifier,
        target_leaves_member: &target_leaves_member,
        target_realizes_intrinsic: &target_realizes_intrinsic,
        target_realizes_callable: &target_realizes_callable,
        target_realizes_getter: &target_realizes_getter,
        bound_objects_of: &bound_objects_of,
        added_constructors: &added_constructors,
        target_added_constructors,
    };
    for (requires_intrinsic_link, roots) in [(true, roots), (false, ordinary)] {
        match support_unit::emit_support_unit(
            &inputs,
            requires_intrinsic_link,
            roots,
            state,
            support_state,
            diags,
        ) {
            support_unit::UnitFlow::Skip => {}
            support_unit::UnitFlow::Abort => return Vec::new(),
            support_unit::UnitFlow::Emitted(nested_outputs, outputs) => {
                artifacts.extend(nested_outputs);
                artifacts.extend(outputs);
            }
        }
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
        match self.capabilities.callees.enum_reflection(&callee) {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(reason) => {
                self.diags.error(
                    Span::new(0, 0),
                    format!("invalid KLIB enum reflection intrinsic: {reason:?}"),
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
