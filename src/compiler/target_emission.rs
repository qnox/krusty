//! Target emission of checked source files and the program's dependency support.
//!
//! A backend that emits library bodies (dependency support) lowers no source file while the
//! program is still being checked. Each module's checked files wait here, with the module state
//! their backend view borrows, until the whole program is known, so dependency support is closed
//! over every file's uses at once. Runtime conversions can reserve links while lowering and
//! request their selected library bodies afterward. A backend without dependency support lowers
//! each file as soon as it is checked.

use super::{dependency_body_emission, ArtifactOrigin, TargetEmission};
use crate::backend::{
    Artifact, Backend, BackendModuleFacts, CheckedBackendCallables, CheckedBackendClassifiers,
    CheckedIrFile, CheckedIrUnitKind, DependencyExportSignatures,
};
use crate::diag::{DiagSink, Span};
use crate::resolve::PassTwoSymbols;

/// One checked source file, waiting for its target emission.
pub(super) struct RetainedSourceFile {
    raw_source: usize,
    ir: crate::ir::IrFile,
    source: crate::fir::SourceFileId,
    callables: CheckedBackendCallables,
    klib_first_stage_inlining: bool,
    dependency_exports: DependencyExportSignatures,
    plugins_realized: bool,
    safe_call_equalities_folded: bool,
}

/// The module state a checked file's backend view borrows.
struct ModuleState {
    module_name: String,
    stems: Vec<String>,
    symbols: PassTwoSymbols,
    facts: BackendModuleFacts,
    /// The origins each retained file's checked IR names, by raw source.
    file_origins: crate::fx_hash::HashMap<usize, crate::fir::OriginStore>,
}

impl ModuleState {
    /// The origins the checked IR of the retained file `raw_source` names.
    fn file_origins(&self, raw_source: usize) -> &crate::fir::OriginStore {
        self.file_origins
            .get(&raw_source)
            .expect("a retained file keeps the origin store it was checked with")
    }
}

/// A checked source module whose files wait for target emission, with the module state their
/// backend view borrows.
pub(super) struct CheckedModule {
    state: ModuleState,
    files: Vec<RetainedSourceFile>,
}

impl CheckedModule {
    /// Let `transform` rewrite the IR of every file of this module, once, before any is lowered.
    pub(super) fn transform<B: crate::backend::Backend>(
        &mut self,
        transform: &mut dyn super::CheckedModuleTransform,
        index: &crate::fir::ResolvedModuleIndex,
        backend: &B,
        diags: &mut DiagSink,
    ) {
        let dispatched_classes = &backend.dispatched_dependency_classes();
        let same_module_inlining = backend.same_module_inlining();
        let expands_dependency_inline_calls = backend.expands_dependency_inline_calls();
        let added_constructors = backend
            .common_ir_preparation()
            .and_then(|preparation| preparation.target_calls)
            .and_then(|calls| calls.added_constructors);
        let dependency_templates: Option<
            std::rc::Rc<dyn crate::fir_lower::DependencyInlineTemplates>,
        > = if same_module_inlining == crate::ir::SameModuleInlining::ExpandInIr {
            super::dependency_inline_templates::KlibInlineTemplates::of(
                self.state.symbols.shared_semantic_platform(),
                self.state
                    .symbols
                    .native_plugins()
                    .host(&self.state.module_name),
                expands_dependency_inline_calls,
            )
            .map(|templates| {
                std::rc::Rc::new(templates)
                    as std::rc::Rc<dyn crate::fir_lower::DependencyInlineTemplates>
            })
        } else {
            None
        };
        let context = super::ModuleTransformContext {
            symbols: &self.state.symbols,
            index,
            dependency_templates,
        };
        let mut files = self
            .files
            .iter_mut()
            .map(|file| super::ModuleFile {
                source: file.source,
                ir: &mut file.ir,
                callables: &mut file.callables,
            })
            .collect::<Vec<_>>();
        transform.transform(&mut files, &context, diags);
        drop(files);
        if diags.has_errors() {
            return;
        }
        let platform = self.state.symbols.semantic_platform();
        let represented = crate::resolve::RepresentedOverrides::new(platform, dispatched_classes);
        for file in &mut self.files {
            // A rewritten `in` check may compare with bounds the source file never read.
            let classifiers =
                crate::backend::CheckedBackendClassifiers::new(&self.state.facts, platform);
            if let Err(error) =
                file.callables
                    .freeze_membership_dependencies(&file.ir, platform, &classifiers)
            {
                diags.set_file(file.raw_source as u32);
                diags.internal_error(Span::new(0, 0), format!("internal error: {error:?}"));
                return;
            }
            if let Err(error) = super::backend_handoff::record_checked_klib_dependency_facts(
                &mut file.callables,
                platform,
                dispatched_classes,
                &super::backend_handoff::source_read_objects(&file.ir),
                added_constructors,
            ) {
                diags.set_file(file.raw_source as u32);
                diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                return;
            }
            if let Err(identity) = super::builtin_implementations::record_checked(
                &mut file.callables,
                &file.ir,
                self.state.symbols.number_runtime(),
                represented,
            ) {
                diags.set_file(file.raw_source as u32);
                diags.internal_error(
                    Span::new(0, 0),
                    format!(
                        "internal error: transformed IR has no builtin implementation facts for external member {identity:?}"
                    ),
                );
                return;
            }
        }
    }

    /// Record dependency metadata for each transformed source file before target emission consumes
    /// it.
    pub(super) fn observe_metadata<M: crate::backend::DependencyMetadata>(
        &mut self,
        metadata: &M,
        state: &mut M::State,
        diags: &mut DiagSink,
    ) {
        let semantic_platform = self.state.symbols.semantic_platform();
        let native_plugins = self.state.symbols.native_plugins();
        for retained in &mut self.files {
            let mut ir = std::mem::replace(&mut retained.ir, crate::ir::IrFile::with_package(None));
            let mut callables = std::mem::take(&mut retained.callables);
            let dependency_exports = std::mem::take(&mut retained.dependency_exports);
            let exports = {
                let mut file = CheckedIrFile {
                    ir,
                    kind: CheckedIrUnitKind::Source,
                    source: retained.source,
                    classifiers: CheckedBackendClassifiers::new(
                        &self.state.facts,
                        semantic_platform,
                    ),
                    callables,
                    klib_first_stage_inlining: retained.klib_first_stage_inlining,
                    klib_dependency_inline_bodies: None,
                    dependency_exports,
                    native_plugins,
                    module_name: &self.state.module_name,
                    program_module_name: &self.state.module_name,
                    stems: &self.state.stems,
                    origins: self.state.file_origins(retained.raw_source),
                    plugins_realized: retained.plugins_realized,
                    safe_call_equalities_folded: retained.safe_call_equalities_folded,
                };
                let exports = metadata.record_ir_file(&mut file, state, diags);
                ir = file.ir;
                callables = file.callables;
                retained.plugins_realized = file.plugins_realized;
                exports
            };
            retained.ir = ir;
            retained.callables = callables;
            retained.dependency_exports = exports;
        }
    }
}

/// The checked files of one module, in source order, as Pass 2 hands them off.
#[derive(Default)]
pub(super) struct RetainedFiles {
    files: Vec<RetainedSourceFile>,
    origins: crate::fx_hash::HashMap<usize, crate::fir::OriginStore>,
}

impl RetainedSourceFile {
    /// What target emission needs of `file`, a checked source file of the module being checked,
    /// once the borrows of its check are over.
    pub(super) fn detach(raw_source: usize, file: CheckedIrFile<'_>) -> Self {
        debug_assert_eq!(file.kind, CheckedIrUnitKind::Source);
        Self {
            raw_source,
            ir: file.ir,
            source: file.source,
            callables: file.callables,
            klib_first_stage_inlining: file.klib_first_stage_inlining,
            dependency_exports: file.dependency_exports,
            plugins_realized: file.plugins_realized,
            safe_call_equalities_folded: file.safe_call_equalities_folded,
        }
    }
}

impl RetainedFiles {
    /// Keep `file`, a checked source file of the module being checked, for target emission.
    pub(super) fn retain(&mut self, raw_source: usize, file: CheckedIrFile<'_>) {
        self.retain_detached(RetainedSourceFile::detach(raw_source, file));
    }

    /// Keep a file a pool job detached. Files are kept in source order, whatever order they were
    /// checked in.
    pub(super) fn retain_detached(&mut self, file: RetainedSourceFile) {
        self.files.push(file);
    }

    /// Keep the origin store the retained file `raw_source` was checked with.
    pub(super) fn keep_origins(&mut self, raw_source: usize, origins: crate::fir::OriginStore) {
        self.origins.insert(raw_source, origins);
    }

    /// These files, with the module state their backend view borrows.
    pub(super) fn into_module(
        self,
        module_name: &str,
        stems: &[String],
        symbols: PassTwoSymbols,
        mut facts: BackendModuleFacts,
    ) -> CheckedModule {
        for file in &self.files {
            facts.record_transformed_signatures(&file.ir);
        }
        CheckedModule {
            state: ModuleState {
                module_name: module_name.to_owned(),
                stems: stems.to_vec(),
                symbols,
                facts,
                file_origins: self.origins,
            },
            files: self.files,
        }
    }
}

/// Order source units for a backend that needs a superclass's physical layout when it emits a
/// subclass. Use the actualized IR identities, which are also the identities in the layouts.
fn superclass_order(files: Vec<RetainedSourceFile>) -> Vec<RetainedSourceFile> {
    use crate::fx_hash::{HashMap, HashSet};
    use std::collections::BTreeSet;

    let owners: HashMap<_, _> = files
        .iter()
        .enumerate()
        .flat_map(|(file, unit)| {
            unit.ir
                .classes
                .iter()
                .map(move |class| (class.fq_name, file))
        })
        .collect();
    let mut parent_count = vec![0; files.len()];
    let mut dependents = vec![Vec::new(); files.len()];
    for (file, unit) in files.iter().enumerate() {
        let parents: HashSet<_> = unit
            .ir
            .classes
            .iter()
            .filter_map(|class| owners.get(&class.superclass).copied())
            .filter(|&parent| parent != file)
            .collect();
        parent_count[file] = parents.len();
        for parent in parents {
            dependents[parent].push(file);
        }
    }

    let mut ready: BTreeSet<_> = (0..files.len())
        .filter(|&file| parent_count[file] == 0)
        .collect();
    let mut order = Vec::with_capacity(files.len());
    while let Some(file) = ready.pop_first() {
        order.push(file);
        for &dependent in &dependents[file] {
            parent_count[dependent] -= 1;
            if parent_count[dependent] == 0 {
                ready.insert(dependent);
            }
        }
    }
    // A module may have a cycle between files even though its classifier hierarchy is acyclic.
    // Preserve the emission path's existing layout diagnostics for layouts that cannot be ordered
    // at file granularity.
    if order.len() != files.len() || order.iter().copied().eq(0..files.len()) {
        return files;
    }
    let mut files: Vec<_> = files.into_iter().map(Some).collect();
    order
        .into_iter()
        .map(|file| files[file].take().unwrap())
        .collect()
}

/// Emit the dependency support every file of `modules` needs, once for the whole program. Then
/// emit the source files in module order, with superclass layouts available to their subclasses.
pub(super) fn emit_program<B: Backend>(
    modules: Vec<CheckedModule>,
    target: &mut TargetEmission<'_, B>,
    diags: &mut DiagSink,
    artifacts: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    let backend = target.backend;
    let (states, files): (Vec<_>, Vec<_>) = modules
        .into_iter()
        .map(|module| (module.state, module.files))
        .unzip();
    let Some(last) = states.last() else {
        return;
    };
    let mut checked = Vec::new();
    for (state, files) in states.iter().zip(files) {
        let files = if backend.numbers_slots() {
            superclass_order(files)
        } else {
            files
        };
        for retained in files {
            let mut file = CheckedIrFile {
                ir: retained.ir,
                kind: CheckedIrUnitKind::Source,
                source: retained.source,
                classifiers: CheckedBackendClassifiers::new(
                    &state.facts,
                    state.symbols.semantic_platform(),
                ),
                callables: retained.callables,
                klib_first_stage_inlining: retained.klib_first_stage_inlining,
                klib_dependency_inline_bodies: None,
                dependency_exports: retained.dependency_exports,
                native_plugins: state.symbols.native_plugins(),
                module_name: &state.module_name,
                program_module_name: &state.module_name,
                stems: &state.stems,
                origins: state.file_origins(retained.raw_source),
                plugins_realized: retained.plugins_realized,
                safe_call_equalities_folded: retained.safe_call_equalities_folded,
            };
            // A target emitting library bodies builds a range class it does not lay out through
            // the library's own declaration, which support emission below then selects.
            diags.set_file(retained.raw_source as u32);
            if backend.emits_dependency_support() {
                if let Err(error) = crate::backend::range_constructions::realize(
                    &mut file.ir,
                    &file.callables,
                    &|classifier| backend.represents_dependency_classifier(classifier),
                ) {
                    diags.internal_error(Span::new(0, 0), format!("internal error: {error}"));
                    return;
                }
            }
            checked.push((retained.raw_source, state, file));
        }
    }
    if backend
        .common_ir_preparation()
        .is_some_and(|preparation| preparation.enums.builds_entries_by_factory())
    {
        let mut programs = checked
            .iter_mut()
            .map(|(_, _, file)| (&mut file.ir, &mut file.dependency_exports))
            .collect::<Vec<_>>();
        crate::backend::enums::withdraw_unread_entries(&mut programs);
    }
    backend.observe_program_sources(
        target.state,
        &checked.iter().map(|(_, _, file)| file).collect::<Vec<_>>(),
    );
    fn anchor_of<'a>(
        state: &'a ModuleState,
        source: &CheckedIrFile<'a>,
    ) -> dependency_body_emission::DependencyAnchor<'a> {
        dependency_body_emission::DependencyAnchor {
            module_name: &state.module_name,
            program_module_name: source.program_module_name,
            source: source.source,
            stems: &state.stems,
            origins: source.origins,
            facts: &state.facts,
        }
    }
    let floating_text_anchor = checked
        .last()
        .filter(|(_, _, source)| {
            backend.supports_library_floating_point_text()
                && source
                    .ir
                    .reference
                    .at_least(crate::kotlin_version::KotlinVersion::V2_5_0)
        })
        .map(|(_, state, source)| {
            backend.enable_library_floating_point_text(target.state);
            anchor_of(state, source)
        });
    // The functions the target's C runtime calls are emitted with the program's own roots, in the
    // one unit that closes them: no body calls them, and a class a root and a runtime export both
    // reach is materialized once, with the members of both.
    let mut runtime_exports = Vec::new();
    if !last.symbols.runtime_export_roots().is_empty() && !diags.has_errors() {
        let platform = last.symbols.semantic_platform();
        for root in last.symbols.runtime_export_roots() {
            let Some((_, realization)) = platform.external_callable_by_dependency(root) else {
                diags.internal_error(
                    Span::new(0, 0),
                    format!(
                        "internal error: the provider cannot realize the runtime export {root:?}"
                    ),
                );
                return;
            };
            runtime_exports.push(realization);
        }
    }
    let uses = checked
        .iter()
        .map(|(_, state, file)| dependency_body_emission::DependencyUse {
            file,
            facts: &state.facts,
            is_source: true,
        })
        .collect::<Vec<_>>();
    // Published after the sources, so a declined program still emits nothing: the unit the
    // runtime exports share with the program's roots is no object of its own.
    let phase_clock = crate::trace::Stopwatch::start();
    let dependency_artifacts = dependency_body_emission::emit_dependencies(
        &uses,
        &runtime_exports.iter().collect::<Vec<_>>(),
        &last.symbols,
        backend,
        target.state,
        target.dependency_support,
        diags,
    );
    drop(uses);
    crate::trace_compiler!(
        "phase",
        "select and lower the dependency bodies {:?}",
        phase_clock.elapsed()
    );
    let phase_clock = crate::trace::Stopwatch::start();
    for (raw_source, _, file) in checked {
        if diags.has_errors() {
            return;
        }
        diags.set_file(raw_source as u32);
        let initializer_requests = match crate::backend::initializer_declarations(&file) {
            Ok(requests) => requests,
            Err(reason) => {
                diags.internal_error(Span::new(0, 0), format!("internal error: {reason}"));
                return;
            }
        };
        let outputs = lower_checked_file(backend, file, target.state, diags);
        if !diags.has_errors() {
            for declaration in &initializer_requests {
                if backend.emitted_constructor_initializer(target.state, declaration) {
                    target.dependency_support.record_initializer(declaration);
                }
            }
        }
        outputs
            .into_iter()
            .for_each(|artifact| artifacts(ArtifactOrigin::Source(raw_source), artifact));
    }
    crate::trace_compiler!(
        "phase",
        "back end of the source files {:?}",
        phase_clock.elapsed()
    );
    if !diags.has_errors() {
        dependency_artifacts
            .into_iter()
            .for_each(|artifact| artifacts(ArtifactOrigin::DependencySupport, artifact));
    }
    if let Some(anchor) = floating_text_anchor
        .filter(|_| !diags.has_errors() && backend.needs_library_floating_point_text(target.state))
    {
        let Some(text) = last.symbols.floating_point_text() else {
            diags.error(
                Span::new(0, 0),
                "the Wasm standard library has no unique floating-point formatter for Float and Double",
            );
            return;
        };
        dependency_body_emission::emit_dependency_roots(
            dependency_body_emission::DependencyRoots {
                uses: &[],
                anchor,
                runtime: &[&text.realizations[0], &text.realizations[1]],
            },
            &last.symbols,
            backend,
            target.state,
            target.dependency_support,
            diags,
        )
        .into_iter()
        .for_each(|artifact| artifacts(ArtifactOrigin::DependencySupport, artifact));
        if !diags.has_errors() {
            backend.bind_library_floating_point_text(target.state, &text.bindings, diags);
        }
    }
}

/// Lower `file`, a checked source file of a target that emits no dependency support.
pub(super) fn emit_file<B: Backend>(
    raw_source: usize,
    file: CheckedIrFile<'_>,
    target: &mut TargetEmission<'_, B>,
    diags: &mut DiagSink,
    artifacts: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    debug_assert!(!target.backend.emits_dependency_support());
    let outputs = match target.backend.file_state(target.state) {
        Some(mut file_state) => {
            let outputs = lower_checked_file(target.backend, file, &mut file_state, diags);
            target.backend.join_file_state(target.state, file_state);
            outputs
        }
        None => lower_checked_file(target.backend, file, target.state, diags),
    };
    outputs
        .into_iter()
        .for_each(|artifact| artifacts(ArtifactOrigin::Source(raw_source), artifact));
}

/// Fix the source-level divisor exception message for this compilation at the checked-file
/// handoff, after shared transformations have finished cloning its operations and call facts.
pub(super) fn lower_checked_file<B: Backend>(
    backend: &B,
    mut file: CheckedIrFile<'_>,
    state: &mut B::State,
    diags: &mut DiagSink,
) -> Vec<Artifact> {
    use crate::compilation_target::CompilationTarget;
    let target = backend.compilation_target();
    file.fold_safe_call_equalities();
    if matches!(
        target,
        CompilationTarget::Native | CompilationTarget::WasmJs | CompilationTarget::WasmWasi
    ) {
        let message = crate::ir::ZeroDivisorCheck::message_for(target, file.ir.reference);
        for expression in &mut file.ir.exprs {
            if let crate::ir::IrExpr::PrimitiveBinOp {
                zero_divisor: Some(check),
                ..
            } = expression
            {
                *check = check.with_message(message);
            }
        }
        file.callables.apply_zero_divisor_message(message);
    }
    backend.lower_ir_file(file, state, diags)
}
