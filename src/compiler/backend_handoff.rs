//! The frontend/backend boundary of one checked file: freeze what its backend may read.
//!
//! A backend receives the file's common IR, never the frontend symbol table. Dependency callables
//! the IR selected arrive as a frozen copy of their provider's normalized facts, so a backend has
//! no reason to ask the provider about one. Classifiers are not frozen yet: the classifier view
//! still answers a dependency classifier through the provider.

use crate::backend::{
    BackendModuleFacts, CheckedBackendCallables, CheckedBackendClassifiers, CheckedIrFile,
    CheckedIrUnitKind,
};
use crate::diag::{DiagSink, Span};
use crate::fir::SourceFileId;
use crate::resolve::PassTwoSymbols;

mod annotation_defaults;
mod module_functions;
mod plugin_handoff;

pub(super) use annotation_defaults::SourceAnnotationDefaults;

/// The module-wide facts every file of one emission hands its backend alongside its own IR.
pub(super) struct ModuleEmission<'a> {
    pub module_name: &'a str,
    /// The text of the file being handed off, for plugins that record source facts.
    pub text: &'a str,
    /// Each source file's output stem, by source identity.
    pub stems: &'a [String],
    /// Where each checked node came from, for a backend to place what it reports.
    pub origins: &'a crate::fir::OriginStore,
    /// The module's declarations, for plugins that rewrite calls of its functions.
    pub index: &'a crate::fir::ResolvedModuleIndex,
    pub source_annotation_defaults: Option<&'a SourceAnnotationDefaults>,
    /// Actual typealias identities that a common source spelled as expects before realization.
    pub common_expect_aliases: Option<&'a crate::fx_hash::HashSet<crate::types::TypeName>>,
    /// The backend's common-IR preparation policy includes the shared coroutine passes.
    pub common_ir_coroutines: bool,
    /// The dependency classes whose supertype members the backend dispatches itself
    /// ([`crate::backend::Backend::dispatched_dependency_classes`]).
    pub dispatched_classes: &'a [crate::types::TypeName],
    /// The constructors the target's rewrites build for calls a library body makes
    /// ([`crate::backend::target_calls::TargetCalls::added_constructors`]).
    pub added_constructors: Option<crate::backend::target_calls::TargetAddedConstructors>,
    /// The backend appends a `CharSequence` to a `StringBuilder` through its `length` and `get`
    /// ([`crate::backend::Backend::appends_char_sequences_by_index`]).
    pub appends_char_sequences_by_index: bool,
    pub klib_first_stage_inlining: bool,
}

/// Freeze `ir`'s backend view, or report an internal error when a dependency identity the IR holds
/// has no provider answer.
pub(super) fn checked_ir_file<'a>(
    completed: super::CompletedSourceIr,
    source: SourceFileId,
    module_facts: &'a BackendModuleFacts,
    symbols: &'a PassTwoSymbols,
    module: ModuleEmission<'a>,
    diags: &mut DiagSink,
) -> Option<CheckedIrFile<'a>> {
    let mut ir = completed.ir;
    if let Some(defaults) = module.source_annotation_defaults {
        if let Err(interface) = defaults.place_copied_defaults(&mut ir, source, module.text) {
            diags.error(
                Span::new(0, 0),
                format!(
                    "internal error: annotation construction of '{}' is missing its selected module constructor",
                    interface.render()
                ),
            );
            return None;
        }
    }
    let classifiers = CheckedBackendClassifiers::new(module_facts, symbols.semantic_platform());
    // Plugin-generated declarations are part of the file every target receives.
    crate::plugins::declare_enabled(
        &mut ir,
        symbols.native_plugins(),
        module.module_name,
        module_facts.serialization_generated_member_statuses(),
        &classifiers,
    );
    // A suspend function's lowering calls two stdlib declarations the source need not name; select
    // them now from the identities resolution stored before backend entry.
    if module.common_ir_coroutines && !ir.suspend_funs.is_empty() {
        ir.coroutine_runtime = symbols.coroutine_runtime();
    }
    // Range realization orders unsigned values through two stdlib functions the source need not
    // name; select them now, as for the coroutine runtime.
    ir.range_runtime = symbols.range_runtime().clone();
    let mut callables = match CheckedBackendCallables::freeze_with_class_declarations(
        &ir,
        symbols.semantic_platform(),
        &classifiers,
    ) {
        Ok(callables) => callables,
        Err(error) => {
            diags.internal_error(
                Span::new(0, 0),
                format!("internal error: cannot freeze dependency declaration facts: {error:?}"),
            );
            return None;
        }
    };
    if module.appends_char_sequences_by_index {
        if let Some(protocol) = symbols.char_sequence_protocol() {
            if let Err(error) =
                callables.freeze_char_sequence_protocol(protocol, symbols.semantic_platform())
            {
                diags.internal_error(
                    Span::new(0, 0),
                    format!("internal error: cannot freeze the CharSequence members: {error:?}"),
                );
                return None;
            }
        }
    }
    if let Err(error) = record_checked_klib_dependency_facts(
        &mut callables,
        symbols.semantic_platform(),
        module.dispatched_classes,
        &source_read_objects(&ir),
        module.added_constructors,
    ) {
        diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
        return None;
    }
    if let Err(identity) = super::builtin_implementations::record_checked(
        &mut callables,
        &ir,
        symbols.number_runtime(),
        crate::resolve::RepresentedOverrides::new(
            symbols.semantic_platform(),
            module.dispatched_classes,
        ),
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: checked IR has no builtin implementation facts for external member {identity:?}"
            ),
        );
        return None;
    }
    let file_name = module
        .stems
        .get(source.raw() as usize)
        .map(|stem| format!("{}.kt", stem.rsplit(['/', '\\']).next().unwrap_or(stem)))
        .unwrap_or_default();
    let mut parameters = completed.checked_parameters.into_iter().collect::<Vec<_>>();
    parameters.sort_unstable_by_key(|(span, _)| (span.lo, span.hi));
    let mut runtime = plugin_handoff::HandoffRuntime::new(
        symbols.plugin_runtime(),
        &classifiers,
        module.index,
        source,
    );
    let rejections = crate::plugins::record_enabled_source_facts(
        &mut ir,
        symbols.native_plugins(),
        module.module_name,
        &crate::plugins::PluginSourceView {
            text: module.text,
            file_name: &file_name,
            source,
            checked: &plugin_handoff::HandoffSourceFacts {
                source,
                origins: module.origins,
                callables: &callables,
                index: module.index,
                parameters: &parameters,
            },
        },
        &mut runtime,
    );
    if !rejections.is_empty() {
        for rejection in rejections {
            let kind = if rejection.refusal {
                crate::diag::DiagnosticKind::PluginRefusal
            } else {
                crate::diag::DiagnosticKind::Compiler
            };
            diags.error_kind(rejection.span, kind, rejection.message);
        }
        diags.sort_source_order();
        return None;
    }
    // The runtime declarations the plugins' generated code calls join the file's frozen ones.
    let provider = symbols.semantic_platform();
    if let Err(error) = callables
        .freeze_plugin_runtime_callables(runtime.into_bound(), |identity| {
            provider.external_callable(identity)
        })
    {
        diags.internal_error(
            Span::new(0, 0),
            format!("internal error: cannot freeze plugin runtime declaration facts: {error:?}"),
        );
        return None;
    }
    super::capture_storage::retire(
        &mut ir,
        symbols.native_plugins(),
        &completed.local_storage_owners,
    );
    // Each class's declarations are recorded here, before any target lowers them.
    crate::metadata::class_declarations::record_all(&mut ir);
    // Common code typed an `expect` classifier as its own; every target realizes the classifier
    // the `actual typealias` actualizing it names, so the file names that one from here on.
    let (expects, nested_expects) = module_facts.actualized_expects();
    ir.actualize_expects(expects, nested_expects, module.common_expect_aliases);
    Some(CheckedIrFile {
        ir,
        kind: CheckedIrUnitKind::Source,
        source,
        classifiers,
        callables,
        klib_first_stage_inlining: module.klib_first_stage_inlining,
        klib_dependency_inline_bodies: None,
        dependency_exports: Default::default(),
        native_plugins: symbols.native_plugins(),
        module_name: module.module_name,
        program_module_name: module.module_name,
        stems: module.stems,
        origins: module.origins,
        plugins_realized: false,
        safe_call_equalities_folded: false,
    })
}

/// The classifiers of the objects, enums and unsigned arrays the emitted source reads and does not
/// declare: the library classes a unit may materialize, whose inherited members dispatch reaches.
/// A value of an unsigned array type is an instance of its library class, so a call through an
/// interface the class implements reaches the class's overrides, which a target that dispatches a
/// boxed array to them needs emitted
/// ([`crate::backend::Backend::boxes_array_value_classes_by_overrides`]).
pub(super) fn source_read_objects(ir: &crate::ir::IrFile) -> Vec<crate::types::TypeName> {
    let mut objects: Vec<crate::types::TypeName> = Vec::new();
    let mut note = |classifier: crate::types::TypeName| {
        if ir.class_id_by_name(classifier).is_none() && !objects.contains(&classifier) {
            objects.push(classifier);
        }
    };
    for expression in crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
    {
        if let Some(classifier) = crate::ir::instances_read(ir, expression) {
            note(classifier);
        }
    }
    // A signature names the class a value of it has, wherever the body only passes it on.
    for function in &ir.functions {
        function
            .params
            .iter()
            .copied()
            .chain([function.ret])
            .filter_map(crate::ir::unsigned_array_class)
            .for_each(&mut note);
    }
    objects
}

/// Check the KLIB body graph reachable from the frozen callables and store its facts, before the
/// checked callable facts are completed. A refreeze after common preparation checks the graph of
/// the calls the preparation introduced the same way, and a dependency support unit checks the
/// graph its own bodies reach.
pub(super) fn record_checked_klib_dependency_facts(
    callables: &mut CheckedBackendCallables,
    platform: &dyn crate::libraries::SemanticPlatform,
    represented: &[crate::types::TypeName],
    read_objects: &[crate::types::TypeName],
    added_constructors: Option<crate::backend::target_calls::TargetAddedConstructors>,
) -> Result<(), String> {
    let Some(dependency_bodies) = platform.klib_dependency_body_facts() else {
        return Ok(());
    };
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies_reading(
        platform,
        dependency_bodies.bodies(),
        callables.klib_body_callables(),
        represented,
        read_objects,
        added_constructors,
    )
    .map_err(|error| error.to_string())?;
    callables
        .record_klib_dependency_facts(checked)
        .map_err(|identity| {
            format!("checked KLIB body graph has conflicting facts for {identity:?}")
        })
}

/// Run common IR preparations after the target's exact dependency exports have been attached, but
/// before target lowering computes its emission closure. `provider` remains live here, so the
/// final callable freeze includes calls introduced by common lowering. Dependency-support units
/// can use this entry point after their checked unit and exact exports have been constructed.
pub(super) fn prepare_common_ir(
    file: &mut CheckedIrFile<'_>,
    provider: &dyn crate::libraries::SemanticPlatform,
    preparation: crate::backend::CommonIrPreparation,
    coroutine_runtime: Option<crate::ir::IrCoroutineRuntime>,
    enum_entries_factory: Option<crate::fir::EnumEntriesFactory>,
    represented: &[crate::types::TypeName],
    numbers: &crate::ir::number_runtime::IrNumberRuntime,
) -> Result<(), crate::backend::CommonIrPreparationError> {
    // Resolution selected the coroutine runtime declarations once; a unit whose preparation
    // lowers a suspend function records that saved selection.
    if !file.ir.suspend_funs.is_empty() && file.ir.coroutine_runtime.is_none() {
        file.ir.coroutine_runtime = coroutine_runtime;
    }
    // The plugins realize what they declared at the handoff before any other preparation reads
    // it. A KLIB target names no JVM type descriptor for them.
    file.realize_plugins();
    // Coroutine lowering hoists an equality's operands, so the guard has to own the other one
    // before then.
    file.fold_safe_call_equalities();
    crate::backend::source_atomic_fields::realize_source_atomic_fields(&mut file.ir, provider)
        .map_err(crate::backend::CommonIrPreparationError::Invariant)?;
    if preparation.property_reference_values {
        crate::backend::property_reference_values::realize(&mut file.ir);
    }
    crate::backend::counted_loops::realize(
        &mut file.ir,
        &file.callables,
        &file.classifiers,
        preparation.counted_loops,
    );
    let exact_wrapper = file
        .ir
        .reference
        .has(crate::kotlin_version::Quirk::GenericNumberAssertionChecksExactWrapper);
    crate::backend::number_reads::realize(
        &mut file.ir,
        preparation.number_reads,
        exact_wrapper,
        numbers,
    )
    .map_err(crate::backend::CommonIrPreparationError::Invariant)?;
    crate::backend::enums::publish_constants(&mut file.ir, &mut file.dependency_exports);
    let entries_factory = enum_entries_factory.map(|factory| {
        let identity = provider
            .external_callable(factory.function)
            .and_then(|realization| realization.dependency_callable);
        crate::backend::enums::EntriesFactory::bind(
            factory,
            identity.as_ref(),
            &file.dependency_exports,
        )
    });
    crate::backend::enums::realize(
        &mut file.ir,
        preparation.enums,
        entries_factory,
        &mut file.dependency_exports,
    )
    .map_err(crate::backend::CommonIrPreparationError::Invariant)?;
    if let Some(calls) = preparation.target_calls {
        let type_of_targets = crate::backend::target_calls::type_of_targets(&file.ir, provider);
        let ktype_arguments_targets =
            crate::backend::target_calls::ktype_arguments_targets(&file.ir, provider);
        let projection_list = projection_list(provider);
        let reflect_type_of_targets =
            crate::backend::target_calls::reflect_type_of_targets(&file.ir, &file.callables);
        let ktype_construction = crate::resolve::ktype_selection::selected_construction(provider);
        let foreign_struct_targets =
            crate::backend::target_calls::foreign_struct_targets(&file.ir, provider);
        let static_c_function_targets =
            crate::backend::target_calls::static_c_function_targets(&file.ir, provider);
        let struct_bridge = (!foreign_struct_targets.is_empty()
            || !static_c_function_targets.is_empty())
        .then(|| crate::backend::target_calls::struct_bridge(provider))
        .flatten();
        let c_function_invoke_targets =
            crate::backend::target_calls::c_function_invoke_targets(&file.ir, provider);
        let values_ref_targets =
            crate::backend::target_calls::values_ref_targets(&file.ir, provider);
        let memory_scope = (!values_ref_targets.is_empty())
            .then(|| crate::backend::target_calls::memory_scope_bridge(provider))
            .flatten();
        (calls.realize)(
            &mut file.ir,
            &crate::backend::target_calls::TargetCallFacts {
                type_of_targets: &type_of_targets,
                reflect_type_of_targets: &reflect_type_of_targets,
                ktype_construction: ktype_construction.as_ref(),
                ktype_arguments_targets: &ktype_arguments_targets,
                projection_list: projection_list.as_ref(),
                foreign_struct_targets: &foreign_struct_targets,
                c_function_invoke_targets: &c_function_invoke_targets,
                struct_bridge: struct_bridge.as_ref(),
                static_c_function_targets: &static_c_function_targets,
                values_ref_targets: &values_ref_targets,
                memory_scope: memory_scope.as_ref(),
                classifiers: &file.classifiers,
            },
        )?;
    }
    let classifiers = file.classifiers.module();
    let module_name = file.module_name;
    // Every constructor a later module may call, an abstract class's included: its subclass's
    // `super(…)` reaches the entry that fills its omitted defaults.
    let exported_constructors = file
        .dependency_exports
        .constructor_declarations()
        .iter()
        .map(|(constructor, _)| *constructor)
        .collect::<Vec<_>>();
    crate::backend::default_arguments::realize(
        &mut file.ir,
        &mut file.callables,
        |function| {
            file.dependency_exports.callable(function).is_some()
                || file.dependency_exports.is_entry_only(function)
        },
        |constructor| {
            classifiers.declares_instance(
                &crate::backend::instance_links::InstanceEntry::Constructor {
                    module: module_name.into(),
                    declaration: constructor,
                },
            )
        },
        &exported_constructors,
    );
    if file
        .ir
        .reference
        .has(crate::kotlin_version::Quirk::KlibSuspendConversionProducesIdentityClosure)
    {
        crate::backend::function_value_conversions::realize_suspend_closures(&mut file.ir);
    }
    // Inlining rewrote a type-parameter cell to the call-site element, while an uncloned escaping
    // lambda still takes the erased cell. The suspend state machine below stores the cell in its
    // frame by that element, so the two have to agree first.
    {
        use crate::ir::shared_cell_aliases::holders::{
            restore_erased_escaping_capture_holders, CellHolders, ElementCell,
        };
        restore_erased_escaping_capture_holders(
            &mut file.ir,
            &CellHolders {
                holder: &|element| ElementCell::of(element).key(),
                erased: ElementCell::Object.key(),
                constructor_cell: &|_| None,
            },
        );
    }
    crate::backend::coroutines::add_continuation_parameters(&mut file.ir)
        .map_err(crate::backend::CommonIrPreparationError::Suspend)?;
    // The continuation is now part of every suspend adapter, so a suspend reference's physical
    // reflective arity counts it. The identities are recorded here, once, for every backend.
    crate::ir::record_reflective_classifiers(&mut file.ir);
    file.ir.record_function_bridge_parameters(&file.classifiers);

    let plugin_runtime = file.callables.plugin_runtime_bindings();
    let char_sequence_protocol = file.callables.char_sequence_protocol();
    // The refreeze keeps the declarations of the module's classes, as the handoff froze them:
    // the slot plan binds a dependency superclass's published layout by those declarations.
    let mut callables = CheckedBackendCallables::freeze_with_class_declarations(
        &file.ir,
        provider,
        &file.classifiers,
    )
    .map_err(|error| {
        crate::backend::CommonIrPreparationError::Invariant(format!(
            "cannot freeze prepared dependency declarations: {error:?}"
        ))
    })?;
    // The handoff froze the recorded CharSequence selection; the refreeze keeps it, before the
    // checked KLIB graph is recorded, as the handoff orders them.
    if let Some(protocol) = char_sequence_protocol {
        callables
            .freeze_char_sequence_protocol(protocol, provider)
            .map_err(|error| {
                crate::backend::CommonIrPreparationError::Invariant(format!(
                    "cannot refreeze the CharSequence members: {error:?}"
                ))
            })?;
    }
    record_checked_klib_dependency_facts(
        &mut callables,
        provider,
        represented,
        &source_read_objects(&file.ir),
        preparation
            .target_calls
            .and_then(|calls| calls.added_constructors),
    )
    .map_err(crate::backend::CommonIrPreparationError::Invariant)?;
    super::builtin_implementations::record_checked(
        &mut callables,
        &file.ir,
        numbers,
        crate::resolve::RepresentedOverrides::new(provider, represented),
    )
    .map_err(|identity| {
        crate::backend::CommonIrPreparationError::Invariant(format!(
            "prepared IR has no builtin implementation facts for external member {identity:?}"
        ))
    })?;
    callables
        .freeze_plugin_runtime_callables(plugin_runtime, |identity| {
            provider.external_callable(identity)
        })
        .map_err(|error| {
            crate::backend::CommonIrPreparationError::Invariant(format!(
                "cannot refreeze plugin runtime declaration facts: {error:?}"
            ))
        })?;
    file.callables = callables;
    crate::backend::index_bounds::prove(&mut file.ir, &file.callables);
    Ok(())
}

/// The stdlib constructor that builds a `KType`'s `arguments`, as a file-level runtime
/// construction, when the platform declares it.
pub(super) fn projection_list(
    provider: &dyn crate::libraries::SemanticPlatform,
) -> Option<crate::ir::IrRuntimeConstruction> {
    crate::resolve::ktype_selection::selected_projection_list(provider)
}
