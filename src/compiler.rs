//! Compiler orchestration.

mod artifact_origin;
mod backend_handoff;
mod builtin_implementations;
mod capture_storage;
mod checked_body_observer;
pub(crate) mod checked_klib_bodies;
mod declaration_metadata;
mod dependency_body_emission;
mod dependency_inline_serialization;
mod dependency_inline_templates;
mod diagnostic_recovery;
mod emission_session;
mod local_visibility;
mod lowering_failure;
mod metadata_handoff;
mod module_transform;
#[cfg(test)]
mod streaming_tests;
mod target_emission;

use crate::ast::File;
pub use crate::backend::{Artifact, Backend, CheckedIrFile};
use crate::diag::{DiagSink, Span};
use crate::frontend::StreamingSourceSetAnalysis;
pub use artifact_origin::ArtifactOrigin;
pub(crate) use checked_body_observer::{
    CheckedBodyObserver, NoObserver, ObservedBody, ObservedDeclarationUnit, ObservedModule,
    ObservedSource,
};
use diagnostic_recovery::recover_pass_two_diagnostics;
pub use emission_session::{EmissionSession, EmittedDependencyModule};
pub use module_transform::{
    inline_body_was_expanded, CheckedModuleTransform, ModuleFile, ModuleTransformContext,
};

/// Consume the production source-set analysis and require its finalized streaming Pass-1 product
/// before any backend lowering starts.
///
/// `FrontendModule` owns finalized headers plus retained inline/default FIR. Pass 2 receives only
/// that semantic product and owned source text; it discovers ordinary bodies from each sequentially
/// reparsed declaration unit, checks and lowers them, then drops the unit.
pub fn emit_analyzed<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    diags: &mut DiagSink,
) -> Vec<Artifact> {
    let mut outputs = Vec::new();
    emit_analyzed_to(analysis, stems, backend, diags, &mut |artifact| {
        outputs.push(artifact)
    });
    outputs
}

/// [`emit_analyzed`], handing each artifact to `sink` as soon as its source file is emitted instead
/// of holding the whole module's output. The sink sees artifacts in the order `emit_analyzed`
/// returns them, and must not publish them before the caller has checked `diags`: a later file can
/// still fail the compilation.
pub fn emit_analyzed_to<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(Artifact),
) {
    emit_analyzed_with_origins_to(analysis, stems, backend, diags, &mut |_, artifact| {
        sink(artifact)
    });
}

/// [`emit_analyzed_to`], handing each artifact to `sink` with the input it was emitted for.
pub fn emit_analyzed_with_origins_to<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    emit_analyzed_transforming(analysis, stems, backend, None, diags, sink);
}

/// [`emit_analyzed_with_origins_to`] with `transform`, when there is one, run once over every
/// checked file of the module before any of it is lowered for the target, as kotlinc runs an IR
/// plugin. Without one, each file is lowered as it is checked.
pub fn emit_analyzed_transforming<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    transform: Option<&mut dyn CheckedModuleTransform>,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    let mode = match transform {
        Some(transform) => {
            ModuleTransformMode::<NoObserver, fn(NoObserver) -> EmptyTransform>::Transform(
                transform,
            )
        }
        None => ModuleTransformMode::None,
    };
    emit_analyzed_module(analysis, stems, backend, mode, diags, sink);
}

/// [`emit_analyzed_with_origins_to`] running `observer` over Pass 2's checked bodies, then passing
/// the built [`CheckedModuleTransform`] over the retained checked module before target emission.
pub(crate) fn emit_analyzed_with_observer<
    B: Backend,
    O: CheckedBodyObserver,
    T: CheckedModuleTransform,
>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    observer: O,
    into_transform: impl FnOnce(O) -> T,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    emit_analyzed_module(
        analysis,
        stems,
        backend,
        ModuleTransformMode::Observing {
            observer,
            into_transform,
        },
        diags,
        sink,
    );
}

struct EmptyTransform;

impl CheckedModuleTransform for EmptyTransform {
    fn transform(
        &mut self,
        _: &mut [ModuleFile<'_>],
        _: &ModuleTransformContext<'_>,
        _: &mut DiagSink,
    ) {
    }
}

enum ModuleTransformMode<'a, O, F> {
    None,
    Transform(&'a mut dyn CheckedModuleTransform),
    Observing { observer: O, into_transform: F },
}

fn emit_analyzed_module<B: Backend, O: CheckedBodyObserver, T: CheckedModuleTransform>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    backend: &B,
    mut mode: ModuleTransformMode<'_, O, impl FnOnce(O) -> T>,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    let analysis = analysis.into();
    let module_name = analysis.session().module_name().to_owned();
    let platform = analysis.symbols.shared_semantic_platform();
    let mut state = B::State::default();
    let mut dependency_support = dependency_body_emission::DependencySupportState::default();
    let mut target = TargetEmission {
        backend,
        state: &mut state,
        dependency_support: &mut dependency_support,
    };
    let retains_module = !matches!(mode, ModuleTransformMode::None);
    let observing = match &mut mode {
        ModuleTransformMode::Observing { observer, .. } => {
            Some(observer as &mut dyn CheckedBodyObserver)
        }
        ModuleTransformMode::None | ModuleTransformMode::Transform(_) => None,
    };
    let phase_clock = crate::trace::Stopwatch::start();
    let checked = emit_analyzed_into(
        analysis,
        stems,
        &mut target,
        diags,
        PassTwoHooks {
            writes_dependency_klib_ir: false,
            retains_module,
            before_target: None,
            checked_bodies: observing,
            artifacts: &mut *sink,
        },
    );
    crate::trace_compiler!(
        "phase",
        "check and lower every source file {:?}",
        phase_clock.elapsed()
    );
    let phase_clock = crate::trace::Stopwatch::start();
    let mut failures = DependencyDecodeFailures::default();
    failures.report(&*platform, diags);
    if let Some((mut module, index)) = checked.filter(|_| !diags.has_errors()) {
        match mode {
            ModuleTransformMode::None => {}
            ModuleTransformMode::Transform(transform) => {
                module.transform(
                    transform,
                    &index,
                    &backend.dispatched_dependency_classes(),
                    backend.same_module_inlining(),
                    backend.expands_dependency_inline_calls(),
                    backend
                        .common_ir_preparation()
                        .and_then(|preparation| preparation.target_calls)
                        .and_then(|calls| calls.added_constructors),
                    diags,
                );
            }
            ModuleTransformMode::Observing {
                observer,
                into_transform,
            } => {
                let mut transform = into_transform(observer);
                module.transform(
                    &mut transform,
                    &index,
                    &backend.dispatched_dependency_classes(),
                    backend.same_module_inlining(),
                    backend.expands_dependency_inline_calls(),
                    backend
                        .common_ir_preparation()
                        .and_then(|preparation| preparation.target_calls)
                        .and_then(|calls| calls.added_constructors),
                    diags,
                );
            }
        }
        crate::trace_compiler!("phase", "transform the module {:?}", phase_clock.elapsed());
        let phase_clock = crate::trace::Stopwatch::start();
        if !diags.has_errors() {
            target_emission::emit_program(vec![module], &mut target, diags, sink);
        }
        crate::trace_compiler!(
            "phase",
            "emit the program (dependency bodies and code generation) {:?}",
            phase_clock.elapsed()
        );
    }
    let phase_clock = crate::trace::Stopwatch::start();
    failures.report(&*platform, diags);
    if !diags.has_errors() {
        backend.check_module(&state, diags);
    }
    if !diags.has_errors() {
        backend
            .finalize(state, &module_name)
            .into_iter()
            .for_each(|artifact| sink(ArtifactOrigin::Module, artifact));
    }
    crate::trace_compiler!("phase", "finalize {:?}", phase_clock.elapsed());
}

/// A dependency decodes a declaration the first time a compilation asks for it, so a declaration
/// that does not decode is found while the module is lowered or emitted. It is reported once, as
/// soon as it is known to a check, whichever of the checks that is.
#[derive(Default)]
pub(crate) struct DependencyDecodeFailures {
    reported: bool,
}

impl DependencyDecodeFailures {
    pub(crate) fn report(
        &mut self,
        platform: &dyn crate::frontend::FrontendPlatform,
        diags: &mut DiagSink,
    ) {
        if self.reported {
            return;
        }
        if let Some(failure) = platform.dependency_decode_failure() {
            self.reported = true;
            diags.error(Span::new(0, 0), failure);
        }
    }
}

/// Backend state shared by every source module of one target program.
struct TargetEmission<'a, B: Backend> {
    backend: &'a B,
    state: &'a mut B::State,
    dependency_support: &'a mut dependency_body_emission::DependencySupportState,
}

/// Only the successful complete-source path below creates this handoff value. Header-only or
/// manually unfinished IR cannot enter the storage-retirement handoff API.
struct CompletedSourceIr {
    checked_parameters: crate::fx_hash::HashMap<Span, crate::types::Ty>,
    local_storage_owners: crate::fx_hash::HashSet<crate::ir::ClassId>,
    ir: crate::ir::IrFile,
}

/// Sees a checked file before its target representation consumes it.
type BeforeTarget<'a> = dyn FnMut(&mut CheckedIrFile<'_>, &mut DiagSink) + 'a;

/// What one source file reports in Pass 2.
struct SourceReport {
    /// From checking its bodies. kotlinc lists these by position within the file.
    checked: DiagSink,
    /// From lowering the checked file, in report order; `None` when its bodies were not all
    /// checked.
    lowered: Option<DiagSink>,
    /// From handing the lowered file to its target, in report order; `None` when the file was
    /// not lowered. A module that had already failed never hands a file over.
    emitted: Option<DiagSink>,
}

/// One source file's turn in Pass 2: what it consumes, and who sees its results.
struct SourceJob<'a> {
    raw_source: usize,
    /// The checked defaults of this file's declarations.
    default_arguments: &'a mut crate::fir::DefaultArgumentStore,
    report: &'a mut SourceReport,
    before_target: Option<&'a mut BeforeTarget<'a>>,
    checked_bodies: Option<&'a mut dyn CheckedBodyObserver>,
    /// Receives the checked file, lowered and ready for its target.
    take: &'a mut dyn FnMut(CheckedIrFile<'_>, &mut DiagSink),
}

/// What a caller of [`emit_analyzed_into`] sees of Pass 2.
struct PassTwoHooks<'a> {
    writes_dependency_klib_ir: bool,
    /// Keep every checked file for the whole-module transform instead of lowering each as it is
    /// checked, whether or not the target emits dependency support.
    retains_module: bool,
    /// Observes each immutable checked file and may attach dependency-export facts before target
    /// representation consumes it. It sees the files in source order.
    before_target: Option<&'a mut BeforeTarget<'a>>,
    /// Sees each checked body before common lowering consumes it, file by file in source order.
    checked_bodies: Option<&'a mut dyn CheckedBodyObserver>,
    /// Receives each source file's target artifacts once that file is emitted, with the input
    /// each belongs to.
    artifacts: &'a mut dyn FnMut(ArtifactOrigin, Artifact),
}

/// Lower one separately analyzed source module into an existing backend state. Backend
/// validation/finalization belongs to the owner of `state`, after every source module has been
/// supplied.
fn emit_analyzed_into<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    emission: &mut TargetEmission<'_, B>,
    diags: &mut DiagSink,
    hooks: PassTwoHooks<'_>,
) -> Option<(
    target_emission::CheckedModule,
    crate::fir::ResolvedModuleIndex,
)> {
    let backend = emission.backend;
    let PassTwoHooks {
        writes_dependency_klib_ir,
        retains_module,
        mut before_target,
        mut checked_bodies,
        artifacts,
    } = hooks;
    let StreamingSourceSetAnalysis {
        target,
        symbols,
        reparse_sources,
        streamed,
    } = analysis.into();
    let module_name = reparse_sources.session().module_name().to_owned();
    if target != backend.compilation_target() {
        // A checked program carries its target's source rules (which `value class` is inline,
        // for one), so another target's backend cannot consume it.
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: the source set was analyzed for {target:?} but the backend emits for {:?}",
                backend.compilation_target()
            ),
        );
        return None;
    }
    let Some(streamed) = streamed else {
        crate::trace_compiler!(
            "fir",
            "production streaming state is unavailable after Pass 1"
        );
        if !diags.has_errors() && !diags.report_unexplained_failures() {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: module signatures were not finalized before body lowering",
            );
        }
        return None;
    };
    let crate::frontend::StreamedPassState {
        module,
        diagnostic_recovery,
    } = streamed;
    if diagnostic_recovery || diags.has_errors() {
        recover_pass_two_diagnostics(&reparse_sources, &symbols, module, diags);
        return None;
    }
    debug_assert!(
        module.index().declaration_count() >= module.index().len(),
        "every published signature must have stable declaration ownership",
    );
    if reparse_sources.len() != stems.len() {
        diags.internal_error(
            Span::new(0, 0),
            "internal error: source files, stems, and checked types have different lengths",
        );
        return None;
    }
    let (mut index, mut inline_bodies, mut default_arguments, mut source_map) = module.into_parts();
    let common_expect_aliases = index
        .source_fragments()
        .actual_declarations()
        .filter_map(|actual| index.type_alias_header(actual).map(|alias| alias.identity))
        .collect();
    let source_annotation_defaults = (target == crate::compilation_target::CompilationTarget::Jvm)
        .then(|| {
            backend_handoff::SourceAnnotationDefaults::collect(
                &index,
                &mut default_arguments,
                &mut inline_bodies,
                source_map.origins(),
                |id| {
                    reparse_sources
                        .get(id.raw() as usize)
                        .map(|source| source.text())
                },
            )
        });
    let dispatched_classes = backend.dispatched_dependency_classes();
    let backend_module_facts = match crate::backend::BackendModuleFacts::from_resolved_index(&index)
    {
        Ok(facts) if backend.numbers_slots() => facts.with_classes(&index, &|classifier| {
            backend.represents_dependency_classifier(classifier)
        }),
        Ok(facts) => facts,
        Err(error) => {
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: cannot freeze finalized backend classifier facts: {error:?}"
                ),
            );
            return None;
        }
    };
    let source_line_counts = reparse_sources
        .iter()
        .map(crate::frontend::ReparseSource::source_line_count)
        .collect::<Vec<_>>();
    let observed_sources = reparse_sources
        .iter()
        .enumerate()
        .filter(|(_, source)| !source.is_java())
        .map(|(raw, source)| ObservedSource {
            id: crate::fir::SourceFileId::from_raw(raw as u32),
            text: source.text(),
        })
        .collect::<Vec<_>>();
    if let Some(observer) = &mut checked_bodies {
        observer.begin_module(ObservedModule {
            index: &index,
            source_map: &source_map,
            sources: &observed_sources,
        });
    }
    let dependency_platform = symbols.shared_semantic_platform();
    let dependency_plugins = symbols.native_plugins().host(&module_name);
    let prepare_dependency_bodies = |file: &crate::ir::IrFile, roots: &[crate::ir::ExprId]| {
        dependency_inline_serialization::for_roots(
            file,
            roots,
            dependency_platform.as_ref(),
            &dependency_plugins,
        )
    };
    let mut retained = target_emission::RetainedFiles::default();
    // Pass 1 is complete: every source file checks its bodies against this module and publishes
    // its body-local declarations into its own fork, never into the module another file reads.
    source_map.freeze();
    let module_sources = source_map;
    let module_inline_bodies = inline_bodies;
    // Each source file consumes the checked defaults of its own declarations and no others.
    let mut source_defaults = default_arguments.split_by_source(&index, reparse_sources.len());
    index.freeze();
    let module_index = index;
    // One source file, checked and lowered into the file `take` receives. It reads the module and
    // writes only what it is handed, so no file sees what another one did.
    let lower_source = |job: SourceJob<'_>| {
        let SourceJob {
            raw_source,
            default_arguments,
            report,
            before_target,
            checked_bodies,
            take,
        } = job;
        let source = &reparse_sources[raw_source];
        let source_id = crate::fir::SourceFileId::from_raw(raw_source as u32);
        let diags = &mut report.checked;
        let mut unobserved = NoObserver;
        let checked_bodies = checked_bodies.unwrap_or(&mut unobserved);
        let mut index = module_index.fork();
        let mut source_map = module_sources.fork();
        let mut inline_bodies = module_inline_bodies.fork_for_source(source_id);
        let streamed_cache = crate::fir::StreamedModuleProjectionCache::default();
        let mut declaration_cursor = crate::fir::ActiveSourceCursor::new(source_id, &index);
        let mut body_session = crate::fir::BodyCheckSession::default();
        for body in inline_bodies.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        for body in default_arguments.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        let package = source_map
            .get(source_id)
            .map(|file| file.package)
            .filter(|package| *package != crate::types::TypeName::ROOT)
            .map(|package| package.render().replace('/', "."));
        let mut ir = crate::ir::IrFile::with_package(package);
        ir.set_same_module_inlining(backend.same_module_inlining());
        ir.set_target_representation(backend.dependency_classifier_representation());
        // The same per-source features the parser projected onto the file's language policy.
        let features = reparse_sources.features().for_source(source.text());
        ir.recursive_type_of = features.has("JvmSupportRecursiveTypeOf");
        ir.wraps_tail_call_continuations = features.has("WrapContinuationForTailCallFunctions");
        // `CompanionBlocks` is a feature of its own only from the release that split it from
        // `CompanionBlocksAndExtensions`; kotlinc-native's order follows the feature, not the
        // combined one an older release has.
        ir.companion_blocks_enabled =
            features.table().get("CompanionBlocks").is_some() && features.has("CompanionBlocks");
        ir.reference = features.reference();
        ir.source_language = features.language_version();
        ir.record_body_constant_folding(target);
        ir.source_debug =
            crate::ir::SourceDebug::from_map(&source_map, source_id, &source_line_counts);
        ir.source_line_count = ir.source_debug.current_line_count();
        let mut sink = match crate::fir_lower::CommonIrBodySink::new(&index, source_id, &mut ir) {
            Ok(sink) => sink,
            Err(error) => {
                diags.internal_error(
                    Span::new(0, 0),
                    format!("internal error: cannot initialize FIR lowering: {error:?}"),
                );
                // A failed source lowers nothing, so its checked defaults are dropped with it.
                default_arguments.take_for_source(&index, source_id);
                return None;
            }
        };
        metadata_handoff::attach_stable_function_inference_metadata(
            source_id,
            &index,
            sink.ir_mut(),
        );
        if backend.same_module_inlining() == crate::ir::SameModuleInlining::ExpandInIr {
            if let Some(templates) = dependency_inline_templates::KlibInlineTemplates::of(
                symbols.shared_semantic_platform(),
                symbols.native_plugins().host(&module_name),
                backend.expands_dependency_inline_calls(),
            ) {
                sink.provide_dependency_templates(std::rc::Rc::new(templates));
            } else {
                crate::trace_compiler!("lower", "the platform serializes no inline templates");
            }
        }
        if let Err(error) = sink.accept_initial_inline_bodies(&index, &inline_bodies) {
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: cannot consume inline FIR: {}",
                    lowering_failure::describe(&error, symbols.semantic_platform())
                ),
            );
            default_arguments.take_for_source(&index, source_id);
            return None;
        }
        // Stable callable defaults must precede ordinary body lowering: the tailrec transform
        // expands an omitted self-call argument from the already-attached default. Defaults whose
        // exact body-local owner is not complete remain retained for the final sweep below.
        if let Err(error) = sink.accept_default_arguments(&index, &inline_bodies, default_arguments)
        {
            crate::trace_compiler!("fir", "default FIR lowering failed: {error:?}");
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: default FIR lowering failed: {}",
                    lowering_failure::describe(&error, symbols.semantic_platform())
                ),
            );
            return None;
        }
        let mut source_failed = false;
        let mut source_rejected = false;
        let mut checked_parameters = default_arguments.checked_parameters.take(source_id);
        checked_parameters.extend(inline_bodies.checked_parameters.take(source_id));
        source.visit_declaration_units(reparse_sources.features(), diags, |active_file, diags| {
            if source_failed {
                return;
            }
            let active = match declaration_cursor.bind_next(&active_file, source_id, &index) {
                Ok(active) => active,
                Err(error) => {
                    diags.internal_error(
                        Span::new(0, 0),
                        format!(
                            "internal error: cannot bind sequential declaration unit: {error:?}"
                        ),
                    );
                    source_failed = true;
                    return;
                }
            };
            checked_bodies.observe_declaration_unit(ObservedDeclarationUnit {
                index: &index,
                file: &active_file,
                declarations: &active,
                source: source_id,
            });
            metadata_handoff::accept_active_debug_metadata(
                &index,
                &active_file,
                &active,
                sink.ir_mut(),
            );
            let work = match active.ordinary_body_work(&active_file, source_id, &index) {
                Ok(work) => work,
                Err(error) => {
                    diags.internal_error(
                        Span::new(0, 0),
                        format!("internal error: cannot enumerate live bodies: {error:?}"),
                    );
                    source_failed = true;
                    return;
                }
            };
            let groups = active_body_check_groups(work, &active_file, &active, &index);
            crate::trace_compiler!(
                "fir",
                "Pass 2 bound sequential declaration unit groups={}",
                groups.len(),
            );
            for group in groups {
                let diagnostics_start = diags.diags.len();
                if !consume_body_group(
                    ActiveBodyGroup {
                        file: &active_file,
                        declarations: &active,
                        raw_source,
                        source: source_id,
                        group: &group,
                        streamed_cache: &streamed_cache,
                    },
                    BodyGroupConsumers {
                        symbols: &symbols,
                        index: &mut index,
                        source_map: &mut source_map,
                        inline_bodies: &mut inline_bodies,
                        session: &mut body_session,
                        sink: &mut sink,
                        observer: &mut *checked_bodies,
                        checked_parameters: &mut checked_parameters,
                        diags,
                    },
                ) {
                    let internal_failure = diags.diags[diagnostics_start..]
                        .iter()
                        .any(|diagnostic| diagnostic.msg.starts_with("internal error:"));
                    if internal_failure {
                        source_failed = true;
                        return;
                    }
                    // A rejected ordinary body produces no FIR/IR, but it does not invalidate
                    // the stable declaration stream. Continue with later independent units so
                    // one source error cannot suppress the rest of Pass-2 diagnostics.
                    source_rejected = true;
                }
            }
            // Property storage/accessor realizations can be created while consuming the group, so
            // refresh their line-only metadata before this bounded parser unit is dropped.
            metadata_handoff::accept_active_debug_metadata(
                &index,
                &active_file,
                &active,
                sink.ir_mut(),
            );
            // `active_file`, its AST-keyed semantic tables, and checked FIR temporaries all
            // drop when this callback returns, before the parser resumes with the next unit.
        });
        // The first inline sweep intentionally left templates owned by deferred body-local
        // classifiers in the retained store. Every successfully checked group has now published
        // and refreshed its exact owner, so materialize those templates even when no ordinary
        // caller happened to demand them.
        if let Err(error) = sink.accept_inline_bodies(&index, &inline_bodies) {
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: cannot consume completed body-local inline FIR: {}",
                    lowering_failure::describe(&error, symbols.semantic_platform())
                ),
            );
            source_failed = true;
        }
        // Body-local callable owners acquire their complete semantic headers while the active
        // Pass-2 groups above are checked. Their retained defaults must cross into common IR only
        // after that exact publication; consuming them before the groups creates a body without a
        // callable owner. Inline dependencies of a default are materialized at this same boundary.
        if let Err(error) = sink.accept_default_arguments(&index, &inline_bodies, default_arguments)
        {
            crate::trace_compiler!("fir", "default FIR lowering failed: {error:?}");
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: default FIR lowering failed: {}",
                    lowering_failure::describe(&error, symbols.semantic_platform())
                ),
            );
            source_failed = true;
        }
        // Every body is checked: what follows is reported apart, after the module has ordered
        // the checks' diagnostics.
        let diags = report.lowered.insert(diags.for_source(raw_source as u32));
        if !source_failed && !declaration_cursor.is_finished() {
            diags.internal_error(
                Span::new(0, 0),
                "internal error: declaration header stream was not consumed by source reparsing",
            );
            source_failed = true;
        }
        if source_failed || source_rejected {
            return None;
        }
        let backend_classifiers = crate::backend::CheckedBackendClassifiers::new(
            &backend_module_facts,
            symbols.semantic_platform(),
        );
        if let Err(error) = sink.finish(&index, |classifier| {
            crate::backend::BackendClassifierSource::redeclared_dependency_module(
                &backend_classifiers,
                classifier,
            )
            .is_some()
        }) {
            crate::trace_compiler!("fir", "FIR lowering failed: {error:?}");
            diags.internal_error(
                Span::new(0, 0),
                format!(
                    "internal error: FIR lowering failed: {}",
                    lowering_failure::describe(&error, symbols.semantic_platform())
                ),
            );
            return None;
        }
        if diags.has_errors() {
            return None;
        }
        let diags = report.emitted.insert(diags.for_source(raw_source as u32));
        let common_ir_preparation = backend.common_ir_preparation();
        let mut file = backend_handoff::checked_ir_file(
            CompletedSourceIr {
                local_storage_owners: capture_storage::source_owners(&ir, &index, source_id),
                ir,
                checked_parameters,
            },
            source_id,
            &backend_module_facts,
            &symbols,
            backend_handoff::ModuleEmission {
                module_name: &module_name,
                text: source.text(),
                stems,
                origins: source_map.origins(),
                index: &index,
                source_annotation_defaults: source_annotation_defaults.as_ref(),
                common_expect_aliases: source.is_common().then_some(&common_expect_aliases),
                common_ir_coroutines: common_ir_preparation.is_some(),
                dispatched_classes: &dispatched_classes,
                added_constructors: common_ir_preparation
                    .and_then(|preparation| preparation.target_calls)
                    .and_then(|calls| calls.added_constructors),
                appends_char_sequences_by_index: backend.appends_char_sequences_by_index(),
                klib_first_stage_inlining: features
                    .has("IrIntraModuleInlinerBeforeKlibSerialization"),
            },
            diags,
        )?;
        let writes_target_klib_ir = backend.writes_klib_ir();
        if file.klib_first_stage_inlining
            && features.has("IrCrossModuleInlinerBeforeKlibSerialization")
            && (writes_target_klib_ir || writes_dependency_klib_ir)
        {
            file.klib_dependency_inline_bodies = Some(&prepare_dependency_bodies);
        }
        if let Some(before_target) = before_target {
            before_target(&mut file, diags);
        }
        if !writes_target_klib_ir {
            file.klib_dependency_inline_bodies = None;
        }
        if diags.has_errors() {
            return None;
        }
        if let Some(preparation) = common_ir_preparation {
            if let Err(error) = backend_handoff::prepare_common_ir(
                &mut file,
                symbols.semantic_platform(),
                preparation,
                symbols.coroutine_runtime(),
                symbols.enum_entries_factory(),
                &dispatched_classes,
                symbols.number_runtime(),
            ) {
                backend.report_common_ir_preparation_error(&error, diags);
                return None;
            }
        }
        take(file, diags);
        Some(source_map.into_origins())
    };
    // A target emitting library bodies emits each file once the whole program is checked, so
    // its dependency support closes over every file's uses.
    let retains = backend.emits_dependency_support() || retains_module;
    // Java declaration headers participated in Pass 1 through the platform provider. Java
    // executable bodies belong to javac and are never reparsed or lowered as Kotlin units.
    let kotlin_sources = reparse_sources
        .iter()
        .zip(&mut source_defaults)
        .enumerate()
        .filter(|(_, (source, _))| !source.is_java())
        .map(|(raw_source, (_, default_arguments))| (raw_source, default_arguments));
    // Each file reports into sinks of its own, which the module takes over in source order.
    let source_report = |diags: &DiagSink, raw_source: usize| SourceReport {
        checked: diags.for_source(raw_source as u32),
        lowered: None,
        emitted: None,
    };
    // Files nobody watches in order, each lowered against a state of its own, are independent
    // jobs: a fixed pool of threads runs them, and the module takes their results over in source
    // order, so what it reports and emits is what one thread would.
    let file_states = (!retains && before_target.is_none() && checked_bodies.is_none())
        .then(|| {
            reparse_sources
                .iter()
                .filter(|source| !source.is_java())
                .map(|_| backend.file_state(emission.state))
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    if let Some(file_states) = file_states {
        let jobs = kotlin_sources
            .zip(file_states)
            .map(|((raw_source, default_arguments), state)| {
                let report = source_report(diags, raw_source);
                (raw_source, default_arguments, report, state)
            })
            .collect::<Vec<_>>();
        let threads = reparse_sources.session().worker_threads();
        crate::worker_pool::run_in_order(
            crate::worker_pool::PoolSize::new(threads),
            jobs,
            || (),
            |_, (raw_source, default_arguments, mut report, mut state)| {
                let mut outputs = None;
                lower_source(SourceJob {
                    raw_source,
                    default_arguments,
                    report: &mut report,
                    before_target: None,
                    checked_bodies: None,
                    take: &mut |file, diags| {
                        outputs = Some(target_emission::lower_checked_file(
                            backend, file, &mut state, diags,
                        ));
                    },
                });
                (raw_source, report, outputs.map(|outputs| (state, outputs)))
            },
            |_, (raw_source, mut report, emitted)| {
                diags.set_file(raw_source as u32);
                // A file that starts after the module has failed is checked and never handed to
                // its target. This one started without knowing, so what its target made of it
                // is dropped here.
                let module_failed = diags.has_errors();
                absorb_checked_source(diags, &mut report);
                if module_failed {
                    return;
                }
                if let Some(mut emitted) = report.emitted {
                    diags.absorb(&mut emitted);
                }
                if let Some((state, outputs)) = emitted {
                    backend.join_file_state(emission.state, state);
                    for artifact in outputs {
                        artifacts(ArtifactOrigin::Source(raw_source), artifact);
                    }
                }
            },
        );
    } else if backend.emits_dependency_support()
        && !retains_module
        && before_target.is_none()
        && checked_bodies.is_none()
    {
        // A target that emits the whole program at once still checks and lowers each file on its
        // own: the pool runs the files, and the module keeps them in source order for emission.
        let jobs = kotlin_sources
            .map(|(raw_source, default_arguments)| {
                (
                    raw_source,
                    default_arguments,
                    source_report(diags, raw_source),
                )
            })
            .collect::<Vec<_>>();
        let threads = reparse_sources.session().worker_threads();
        crate::worker_pool::run_in_order(
            crate::worker_pool::PoolSize::new(threads),
            jobs,
            || (),
            |_, (raw_source, default_arguments, mut report)| {
                let mut kept = None;
                let origins = lower_source(SourceJob {
                    raw_source,
                    default_arguments,
                    report: &mut report,
                    before_target: None,
                    checked_bodies: None,
                    take: &mut |file, _| {
                        kept = Some(target_emission::RetainedSourceFile::detach(
                            raw_source, file,
                        ));
                    },
                });
                (raw_source, report, kept, origins)
            },
            |_, (raw_source, mut report, kept, origins)| {
                diags.set_file(raw_source as u32);
                // A file that starts after the module has failed is checked and never kept.
                // This one started without knowing, so it is dropped here.
                let module_failed = diags.has_errors();
                absorb_checked_source(diags, &mut report);
                if module_failed {
                    return;
                }
                if let Some(mut emitted) = report.emitted {
                    diags.absorb(&mut emitted);
                }
                if let Some(file) = kept {
                    retained.retain_detached(file);
                }
                if let Some(origins) = origins {
                    retained.keep_origins(raw_source, origins);
                }
            },
        );
    } else {
        for (raw_source, default_arguments) in kotlin_sources {
            diags.set_file(raw_source as u32);
            let mut report = source_report(diags, raw_source);
            let origins = lower_source(SourceJob {
                raw_source,
                default_arguments,
                report: &mut report,
                before_target: match &mut before_target {
                    Some(hook) => Some(&mut **hook),
                    None => None,
                },
                checked_bodies: match &mut checked_bodies {
                    Some(observer) => Some(&mut **observer),
                    None => None,
                },
                take: &mut |file, diags| {
                    if retains {
                        retained.retain(raw_source, file);
                    } else {
                        target_emission::emit_file(raw_source, file, emission, diags, artifacts);
                    }
                },
            });
            absorb_checked_source(diags, &mut report);
            if let Some(mut emitted) = report.emitted {
                diags.absorb(&mut emitted);
            }
            if let Some(origins) = origins.filter(|_| retains) {
                retained.keep_origins(raw_source, origins);
            }
        }
    }
    assert!(
        source_defaults
            .iter()
            .all(crate::fir::DefaultArgumentStore::is_empty),
        "Pass 2 must consume every checked signature default"
    );
    (backend.emits_dependency_support() || retains_module).then(|| {
        (
            retained.into_module(&module_name, stems, symbols, backend_module_facts),
            module_index,
        )
    })
}

/// The module takes over what one file reported while its bodies were checked and lowered.
fn absorb_checked_source(diags: &mut DiagSink, report: &mut SourceReport) {
    diags.absorb(&mut report.checked);
    if let Some(lowered) = &mut report.lowered {
        // Pass 1 checked every signature-owned default and reported its diagnostics; the
        // authoritative body check sees the same expressions again. kotlinc reports each once and
        // lists a file's diagnostics by position, whichever member its checker visited first.
        diags.collapse_duplicates_from(0);
        diags.sort_source_order();
        diags.absorb(lowered);
    }
}

/// Lowers for whatever target the analysis was checked for: common IR is target-neutral.
struct DiscardCommonIr(crate::compilation_target::CompilationTarget);

impl Backend for DiscardCommonIr {
    type State = ();

    fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
        self.0
    }

    fn lower_ir_file(
        &self,
        _file: crate::backend::CheckedIrFile<'_>,
        _state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        Vec::new()
    }

    fn finalize(&self, _state: Self::State, _module_name: &str) -> Vec<Artifact> {
        Vec::new()
    }
}

/// Stream production checked FIR through common lowering and immediately discard each completed IR
/// file. This is the lowering-only conformance boundary: callers do not construct a target backend,
/// and target realization or emission cannot influence the result.
pub fn lower_analyzed_to_common_ir(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    diags: &mut DiagSink,
) {
    let analysis = analysis.into();
    let backend = DiscardCommonIr(analysis.target);
    let outputs = emit_analyzed(analysis, stems, &backend, diags);
    assert!(
        outputs.is_empty(),
        "the common-lowering census must not produce target artifacts"
    );
}

/// Pass 2 of an analyzed source set, checked and lowered as [`lower_analyzed_to_common_ir`] does,
/// with `observer` seeing each checked body before common lowering consumes it.
pub(crate) fn lower_analyzed_observing(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    observer: &mut dyn CheckedBodyObserver,
    diags: &mut DiagSink,
) {
    let analysis = analysis.into();
    let backend = DiscardCommonIr(analysis.target);
    let mut dependency_support = dependency_body_emission::DependencySupportState::default();
    // A backend without dependency support emits each file as it is checked: nothing is retained.
    let _ = emit_analyzed_into(
        analysis,
        stems,
        &mut TargetEmission {
            backend: &backend,
            state: &mut (),
            dependency_support: &mut dependency_support,
        },
        diags,
        PassTwoHooks {
            writes_dependency_klib_ir: false,
            retains_module: false,
            before_target: None,
            checked_bodies: Some(observer),
            artifacts: &mut |_, _| {
                panic!("lowering without a target must not produce target artifacts")
            },
        },
    );
}

#[derive(Debug)]
struct BodyCheckGroup {
    root: crate::fir::DeclarationId,
    bodies: crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    work: Vec<crate::fir::BodyWorkItem>,
    /// Local and anonymous classifiers declared inside this group's bodies. Checking those bodies
    /// checks them, so their declaration metadata is handed off with this group's result.
    local_classifiers: Vec<crate::fir::DeclarationId>,
}

/// Partition one active source's stable work by the parser declaration subtree needed to recreate
/// its lexical scopes. Named classifiers are independently reparsed roots; local/anonymous
/// classifiers remain with the enclosing callable that introduces them.
fn body_check_groups(
    work: Vec<(crate::fir::DeclarationId, crate::fir::BodyWorkItem)>,
) -> Vec<BodyCheckGroup> {
    let mut groups = Vec::<(crate::fir::DeclarationId, BodyCheckGroup)>::new();
    for (root, unit) in work {
        crate::trace_compiler!(
            "fir",
            "Pass 2 group body={:?} kind={:?} root={root:?}",
            unit.declaration,
            unit.kind,
        );
        let position = groups
            .iter()
            .position(|(candidate, _)| *candidate == root)
            .unwrap_or_else(|| {
                groups.push((
                    root,
                    BodyCheckGroup {
                        root,
                        bodies: crate::fx_hash::HashSet::default(),
                        work: Vec::new(),
                        local_classifiers: Vec::new(),
                    },
                ));
                groups.len() - 1
            });
        let group = &mut groups[position].1;
        group.bodies.insert(unit.declaration);
        group.work.push(unit);
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// Reconstruct checker roots from the one parser unit that is live now. Source containment is
/// consulted only inside that unit to repair parser-hoisted local classifiers; no resulting root
/// survives the callback.
fn active_body_check_groups(
    mut work: Vec<crate::fir::BodyWorkItem>,
    file: &File,
    active: &crate::fir::ActiveSourceDeclarations,
    index: &crate::fir::ResolvedModuleIndex,
) -> Vec<BodyCheckGroup> {
    fn ordinary_root(
        declaration: crate::fir::DeclarationId,
        index: &crate::fir::ResolvedModuleIndex,
    ) -> crate::fir::DeclarationId {
        crate::fir::checker_root(
            index,
            declaration,
            |declaration| index.declaration_anchor(declaration),
            |declaration| index.local_classifier_lexical_root(declaration),
        )
    }

    // Parser hoisting may enumerate a local classifier before the executable declaration that
    // creates it. Check by the live unit's lexical order so the enclosing body publishes capture
    // state before a nested member consumes it. This ordering is computed from the active AST and
    // disappears with it; no Pass-1 coordinate participates.
    work.sort_by_key(|unit| {
        active
            .span(file, unit.declaration)
            .map_or((u32::MAX, u32::MAX, unit.declaration), |span| {
                (span.lo, span.hi, unit.declaration)
            })
    });
    let declarations = work.iter().map(|unit| unit.declaration).collect::<Vec<_>>();
    let mut rooted = Vec::with_capacity(work.len());
    for unit in work {
        let mut root = ordinary_root(unit.declaration, index);
        let root_is_orphaned_local_classifier =
            index.declaration_anchor(root).is_some_and(|anchor| {
                anchor.kind == crate::fir::DeclarationKind::Classifier
                    && anchor.owner.is_none()
                    && index.declaration_header(root).is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    })
            });
        if root_is_orphaned_local_classifier {
            if let Some(classifier_span) = active.span(file, root) {
                if let Some(enclosing) = declarations
                    .iter()
                    .copied()
                    .filter(|candidate| *candidate != root)
                    .filter_map(|candidate| {
                        active.span(file, candidate).map(|span| (candidate, span))
                    })
                    .filter(|(_, span)| {
                        span.lo <= classifier_span.lo
                            && classifier_span.hi <= span.hi
                            && *span != classifier_span
                    })
                    .min_by_key(|(_, span)| span.hi - span.lo)
                    .map(|(candidate, _)| candidate)
                {
                    root = ordinary_root(enclosing, index);
                }
            }
        }
        rooted.push((root, unit));
    }
    let mut groups = body_check_groups(rooted);
    // Declaration annotations and other checked header metadata are consumed during this same
    // bounded Pass-2 reparse. A classifier with no executable body (most notably an interface or
    // annotation class) still needs one semantic group, and so does a top-level property or
    // function without one (a `lateinit var`, an `external fun`); tying metadata handoff to body
    // presence silently dropped their annotations, `@set:JvmName` among them. This group selects
    // no body and retains no syntax/FIR after the callback.
    for declaration in active.stable_declarations().filter(|declaration| {
        index
            .declaration_header(*declaration)
            .is_some_and(|header| match header.kind {
                crate::fir::DeclarationKind::Classifier => true,
                crate::fir::DeclarationKind::Property | crate::fir::DeclarationKind::Function => {
                    index
                        .declaration_anchor(*declaration)
                        .is_some_and(|anchor| anchor.owner.is_none())
                }
                _ => false,
            })
    }) {
        if groups.iter().any(|group| group.root == declaration) {
            continue;
        }
        // A local classifier is checked with the body that declares it, so its metadata belongs
        // to the innermost group whose root encloses it. A group of its own would check nothing.
        let local = index
            .declaration_header(declaration)
            .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS));
        let enclosing = local
            .then(|| active.span(file, declaration))
            .flatten()
            .and_then(|classifier_span| {
                groups
                    .iter()
                    .enumerate()
                    .filter(|(_, group)| !group.work.is_empty())
                    .filter_map(|(position, group)| {
                        active.span(file, group.root).map(|span| (position, span))
                    })
                    .filter(|(_, span)| {
                        span.lo <= classifier_span.lo && classifier_span.hi <= span.hi
                    })
                    .min_by_key(|(_, span)| span.hi - span.lo)
                    .map(|(position, _)| position)
            });
        if let Some(position) = enclosing {
            groups[position].local_classifiers.push(declaration);
            continue;
        }
        groups.push(BodyCheckGroup {
            root: declaration,
            bodies: crate::fx_hash::HashSet::default(),
            work: Vec::new(),
            local_classifiers: Vec::new(),
        });
    }
    groups.sort_by_key(|group| {
        active
            .span(file, group.root)
            .map_or((u32::MAX, u32::MAX, group.root), |span| {
                (span.lo, span.hi, group.root)
            })
    });
    groups
}

fn check_body_group(
    active_group: ActiveBodyGroup<'_>,
    symbols: &crate::resolve::PassTwoSymbols,
    index: &mut crate::fir::ResolvedModuleIndex,
    diags: &mut DiagSink,
) -> Option<crate::resolve::TypeInfo> {
    let ActiveBodyGroup {
        file: active_file,
        declarations: active,
        raw_source,
        source: source_id,
        group,
        streamed_cache,
    } = active_group;
    let diagnostics_start = diags.diags.len();
    let selected_roots =
        crate::fx_hash::HashSet::from_iter([active.span(active_file, group.root)?]);
    let body_spans = group
        .bodies
        .iter()
        .filter_map(|declaration| active.span(active_file, *declaration))
        .collect::<Vec<_>>();
    if body_spans.len() != group.bodies.len() {
        let missing = group
            .bodies
            .iter()
            .filter(|declaration| active.span(active_file, **declaration).is_none())
            .copied()
            .collect::<Vec<_>>();
        crate::trace_compiler!(
            "fir",
            "active body declarations without parser bindings root={:?} missing={missing:?}",
            group.root,
        );
        diags.internal_error(
            Span::new(0, 0),
            "internal error: active body declaration has no parser binding",
        );
        return None;
    }
    // A constructor, initializer, accessor, and nested anonymous member can legitimately share the
    // same enclosing expression span. The checker selects syntax regions, so deduplicate only after
    // proving that every stable body declaration has an active parser binding.
    let mut selected_bodies = body_spans
        .into_iter()
        .collect::<crate::fx_hash::HashSet<_>>();
    if selected_bodies.len() != group.bodies.len() {
        crate::trace_compiler!(
            "fir",
            "active body declarations share parser spans root={:?} bindings={:?}",
            group.root,
            group
                .bodies
                .iter()
                .map(|declaration| (*declaration, active.span(active_file, *declaration)))
                .collect::<Vec<_>>(),
        );
    }
    // A local declaration's stable owner chain names the executable declarations whose lexical
    // scopes introduce it. Re-enter those ancestor bodies during this active reparse so nested
    // class headers, captures, and local bindings are checked on their real tower rungs. They are
    // traversal-only: `group.work` still contains only the requested ordinary FIR bodies, and these
    // transient parser spans disappear with the callback.
    for &body in &group.bodies {
        let mut current = body;
        while let Some(owner) = index
            .declaration_header(current)
            .and_then(|header| header.owner)
            .or_else(|| {
                index
                    .declaration_anchor(current)
                    .and_then(|anchor| anchor.owner)
            })
        {
            if owner == group.root {
                if !index
                    .declaration_header(owner)
                    .is_some_and(|header| header.kind == crate::fir::DeclarationKind::Classifier)
                {
                    if let Some(span) = active.span(active_file, owner) {
                        selected_bodies.insert(span);
                    }
                }
                break;
            }
            if let Some(span) = active.span(active_file, owner) {
                selected_bodies.insert(span);
            }
            current = owner;
        }
    }
    let metadata_classifiers = std::iter::once(group.root)
        .chain(group.local_classifiers.iter().copied())
        .collect::<Vec<_>>();
    let mut info = crate::resolve::check_selected_declarations_in_pass_two(
        crate::resolve::SourceFileUnit {
            file: active_file,
            file_index: raw_source as u32,
        },
        crate::resolve::SpanBodySelection {
            declarations: &selected_roots,
            bodies: &selected_bodies,
            stable_bodies: &group.bodies,
            metadata_classifiers: &metadata_classifiers,
        },
        active,
        symbols,
        index,
        streamed_cache,
        diags,
    );
    // Capture discovery and the authoritative body check enter the same active lexical headers.
    // Keep one exact source diagnostic when both observe the same invalid declaration.
    diags.collapse_duplicates_from(diagnostics_start);
    if diags.diags[diagnostics_start..]
        .iter()
        .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
    {
        return None;
    }
    if let Err(declarations) = crate::resolve::publish_checked_local_signatures_in_pass_two_root(
        active_file,
        active,
        source_id,
        symbols.semantic_platform(),
        &info,
        index,
        group.root,
        &group.bodies,
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: checked local signatures were not publishable: {declarations:?}"
            ),
        );
        return None;
    }
    // The body-local override plans published above can name external declarations no checked
    // selection reached; freeze their builtin implementation facts with the unit's own.
    if let Err(identity) = crate::resolve::record_override_edges(
        &mut info.builtin_implementations,
        index,
        symbols.semantic_platform(),
        raw_source as u32,
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: selected external member has incomplete builtin implementation facts: {identity:?}"
            ),
        );
        return None;
    }
    // Most local classifiers retain public/default visibility, so their first checked body is
    // already final. Repeat the body check only when publishing an override plan actually made a
    // modifier-less member non-public; that later access check must consume the corrected header.
    // Re-entering every body that merely contains a local classifier makes already-published local
    // inheritance edges look like a second declaration and produces spurious `overrides nothing`.
    let inherited_local_visibility =
        local_visibility::group_published_non_public_member(active_file, active, &info, index);
    if !inherited_local_visibility {
        return Some(info);
    }

    // A body-local classifier does not have a stable checked signature until the first traversal
    // has entered its lexical statement and the bridge above has published that signature. The
    // inherited override plan is part of that signature: member access later in the same enclosing
    // body must therefore be checked against the published plan, not the provisional parser
    // declaration. Repeat the ordinary checker after publication instead of duplicating access or
    // override semantics at this orchestration boundary. The first traversal is discovery-only for
    // this group, so replace its diagnostics with the authoritative traversal's exact sequence.
    diags.diags.truncate(diagnostics_start);
    let info = crate::resolve::check_selected_declarations_in_pass_two(
        crate::resolve::SourceFileUnit {
            file: active_file,
            file_index: raw_source as u32,
        },
        crate::resolve::SpanBodySelection {
            declarations: &selected_roots,
            bodies: &selected_bodies,
            stable_bodies: &group.bodies,
            metadata_classifiers: &metadata_classifiers,
        },
        active,
        symbols,
        index,
        streamed_cache,
        diags,
    );
    diags.collapse_duplicates_from(diagnostics_start);
    if diags.diags[diagnostics_start..]
        .iter()
        .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
    {
        return None;
    }
    Some(info)
}

#[derive(Default)]
struct DeferredCheckedBodies(Vec<(crate::fir::BodyOwnerId, crate::fir::FirBody)>);

impl crate::fir::CheckedBodySink for DeferredCheckedBodies {
    fn accept_finalized(&mut self, owner: crate::fir::BodyOwnerId, body: crate::fir::FirBody) {
        self.0.push((owner, body));
    }
}

struct ActiveBodyGroup<'a> {
    file: &'a File,
    declarations: &'a crate::fir::ActiveSourceDeclarations,
    raw_source: usize,
    source: crate::fir::SourceFileId,
    group: &'a BodyCheckGroup,
    streamed_cache: &'a crate::fir::StreamedModuleProjectionCache,
}

struct BodyGroupConsumers<'a, 'ir> {
    symbols: &'a crate::resolve::PassTwoSymbols,
    index: &'a mut crate::fir::ResolvedModuleIndex,
    source_map: &'a mut crate::fir::SourceMap,
    inline_bodies: &'a mut crate::fir::InlineBodyStore,
    session: &'a mut crate::fir::BodyCheckSession,
    sink: &'a mut crate::fir_lower::CommonIrBodySink<'ir>,
    observer: &'a mut dyn CheckedBodyObserver,
    checked_parameters: &'a mut crate::fx_hash::HashMap<Span, crate::types::Ty>,
    diags: &'a mut DiagSink,
}

fn consume_body_group(
    active_group: ActiveBodyGroup<'_>,
    consumers: BodyGroupConsumers<'_, '_>,
) -> bool {
    let ActiveBodyGroup {
        file: active_file,
        declarations: active,
        raw_source,
        source: source_id,
        group,
        streamed_cache,
    } = active_group;
    let BodyGroupConsumers {
        symbols,
        index,
        source_map,
        inline_bodies,
        session: body_session,
        sink,
        observer,
        checked_parameters,
        diags,
    } = consumers;
    let Some(info) = check_body_group(
        ActiveBodyGroup {
            file: active_file,
            declarations: active,
            raw_source,
            source: source_id,
            group,
            streamed_cache,
        },
        symbols,
        index,
        diags,
    ) else {
        return false;
    };
    checked_parameters.extend(info.checked_parameter_types(active_file));
    if let Err(identity) = sink
        .ir_mut()
        .record_external_builtin_implementations(&info.builtin_implementations)
    {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: inconsistent builtin implementation facts for external member {identity:?}"
            ),
        );
        return false;
    }
    if let Err(error) = sink.refresh_body_local_declarations(index) {
        diags.internal_error(
            Span::new(0, 0),
            format!("internal error: cannot publish body-local IR declarations: {error:?}"),
        );
        return false;
    }
    for body in group.work.iter().copied() {
        let mut checked = DeferredCheckedBodies::default();
        let result = crate::fir::check_and_dispatch_active_body_in_session(
            crate::fir::BodyCheckUnit {
                file: active_file,
                info: &info,
                source: source_id,
                index,
            },
            active,
            body,
            source_map.origins_mut(),
            inline_bodies,
            &mut checked,
            body_session,
        );
        let Err(error) = result else {
            for (owner, body) in checked.0 {
                observer.observe(ObservedBody {
                    index,
                    symbols,
                    source_map,
                    file: active_file,
                    declarations: active,
                    source: source_id,
                    owner,
                    body: &body,
                });
                if let Err(error) = sink.accept_streamed_body(index, inline_bodies, owner, body) {
                    diags.internal_error(
                        Span::new(0, 0),
                        format!(
                            "internal error: checked FIR lowering failed: {}",
                            lowering_failure::describe(&error, symbols.semantic_platform())
                        ),
                    );
                    return false;
                }
            }
            continue;
        };
        crate::trace_compiler!("fir", "checked FIR construction failed: {error:?}");
        if let crate::fir::CheckedBodyDriverFailure::Check(failure) = &error {
            if let Some(span) = failure.span {
                if let Some((expression, _)) = active_file
                    .expr_spans
                    .iter()
                    .enumerate()
                    .find(|(_, candidate)| **candidate == span)
                {
                    crate::trace_compiler!(
                        "fir",
                        "failed AST expression {expression}: {:?}",
                        active_file.expr(crate::ast::ExprId(expression as u32)),
                    );
                    for (nested, nested_span) in active_file.expr_spans.iter().enumerate() {
                        if nested != expression
                            && nested_span.lo >= span.lo
                            && nested_span.hi <= span.hi
                        {
                            crate::trace_compiler!(
                                "fir",
                                "nested AST expression {nested}: {:?}",
                                active_file.expr(crate::ast::ExprId(nested as u32)),
                            );
                        }
                    }
                }
            }
        }
        match &error {
            crate::fir::CheckedBodyDriverFailure::Check(failure)
                if failure.kind
                    == crate::fir::BodyCheckFailureKind::LocalVariableCallableReference =>
            {
                diags.error(
                    failure.span.unwrap_or_else(|| Span::new(0, 0)),
                    "references to variables aren't supported yet",
                );
            }
            crate::fir::CheckedBodyDriverFailure::Check(crate::fir::BodyCheckFailure {
                span,
                kind: crate::fir::BodyCheckFailureKind::RecursiveTypeOf(parameter),
            }) => {
                diags.error(
                    span.unwrap_or_else(|| Span::new(0, 0)),
                    format!(
                        "non-reified type parameters with recursive bounds are not supported yet: {parameter}"
                    ),
                );
            }
            crate::fir::CheckedBodyDriverFailure::Check(crate::fir::BodyCheckFailure {
                span,
                kind: crate::fir::BodyCheckFailureKind::StaticCFunctionCaptures(uses),
            }) => {
                let message = if uses.is_empty() {
                    "kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda"
                } else {
                    "kotlinx.cinterop.staticCFunction must take an unbound, non-capturing function or lambda, but captures at:"
                };
                diags.lowering_error(
                    span.unwrap_or_else(|| Span::new(0, 0)),
                    message,
                    uses.iter()
                        .map(|(span, name)| (*span, name.to_string()))
                        .collect(),
                );
            }
            _ => diags.internal_error(
                Span::new(0, 0),
                format!("internal error: checked FIR construction failed: {error:?}"),
            ),
        }
        return false;
    }
    for root in std::iter::once(group.root).chain(group.local_classifiers.iter().copied()) {
        metadata_handoff::attach_checked_declaration_metadata(
            active_file,
            active,
            &info,
            source_id,
            root,
            index,
            sink.ir_mut(),
        );
    }
    true
}

/// Which Pass-1/Pass-2 step refused a declaration in a frontend-only census run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrontendStage {
    /// Pass-1 signature solving never published a pending-free index for the module.
    Signatures,
    /// The active file was rejected before any body could be checked (lex, parse, or check).
    Check,
    /// Checked local signatures could not be published into the stable index.
    LocalSignatures,
    /// AST-to-FIR body checking refused a scheduled body unit.
    FirCheck,
}

impl FrontendStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Signatures => "signatures",
            Self::Check => "check",
            Self::LocalSignatures => "local-signatures",
            Self::FirCheck => "fir-check",
        }
    }
}

/// One frontend refusal, identified without any backend participation.
#[derive(Clone, Debug)]
pub struct FrontendFailure {
    pub stage: FrontendStage,
    pub source: u32,
    pub span: Option<Span>,
    /// Stable classifier for histogramming — a `BodyCheckFailureKind`-style discriminant, not a
    /// user-facing message.
    pub kind: String,
    pub detail: String,
}

/// The result of streaming a source set through the production front end with no backend attached.
#[derive(Clone, Debug, Default)]
pub struct FrontendCensus {
    /// Ordinary body units that produced checked FIR.
    pub bodies: usize,
    pub failures: Vec<FrontendFailure>,
}

impl FrontendCensus {
    pub fn is_conformant(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Every checked body is dropped immediately: a frontend census measures whether checked FIR can be
/// CONSTRUCTED, so nothing downstream of construction may influence the result.
struct DiscardCheckedBodies {
    accepted: usize,
}

impl crate::fir::CheckedBodySink for DiscardCheckedBodies {
    fn accept_finalized(&mut self, _owner: crate::fir::BodyOwnerId, _body: crate::fir::FirBody) {
        self.accepted += 1;
    }
}

/// Stream a source set through the production two-pass front end and report every frontend refusal,
/// with no backend attached.
///
/// This is the measurement instrument for frontend conformance: `fir_lower`, the JVM realization
/// passes, and emission are never constructed, so a backend gap cannot appear in the result and a
/// backend refusal cannot mask a frontend one. Diagnostics reported by the front end itself are
/// counted as refusals too — for a source the reference compiler accepts, a diagnostic IS a
/// conformance failure.
pub fn check_frontend_only(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    diags: &mut DiagSink,
) -> FrontendCensus {
    let StreamingSourceSetAnalysis {
        target: _,
        symbols,
        reparse_sources,
        streamed,
    } = analysis.into();
    let mut census = FrontendCensus::default();
    // A diagnostic the front end has ALREADY reported is the primary failure. Signature
    // finalization also fails whenever an ordinary diagnostic made a signature unsolvable, so
    // reporting the missing streamed index first would file every rejected source under the
    // signature solver and hide the real cause.
    let first_error = diags
        .diags
        .iter()
        .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
        .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.clone()));
    if first_error.is_some() {
        // A failed stable signature cannot enter checked FIR, but it also must not prevent the
        // normal second source pass from finding independent body diagnostics. Consume the compact
        // partial module exactly as emission does, and discard every reparsed unit immediately;
        // this is recovery inside Pass 2, not another source pass or a second checker.
        if let Some(streamed) = streamed {
            recover_pass_two_diagnostics(&reparse_sources, &symbols, streamed.module, diags);
        }
        let (source, span, message) = diags
            .diags
            .iter()
            .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
            .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.clone()))
            .expect("the preexisting frontend error remains after diagnostic recovery");
        census.failures.push(FrontendFailure {
            stage: if message.starts_with("internal error:") {
                FrontendStage::Signatures
            } else {
                FrontendStage::Check
            },
            source,
            span: Some(span),
            kind: if message.starts_with("internal error:") {
                "Internal".to_string()
            } else {
                "Rejected".to_string()
            },
            detail: message,
        });
        return census;
    }
    let Some(streamed) = streamed else {
        census.failures.push(FrontendFailure {
            stage: FrontendStage::Signatures,
            source: 0,
            span: None,
            kind: "NotFinalized".to_string(),
            detail: "module signatures were not finalized before body streaming".to_string(),
        });
        return census;
    };
    let crate::frontend::StreamedPassState {
        module,
        diagnostic_recovery,
    } = streamed;
    if diagnostic_recovery {
        census.failures.push(FrontendFailure {
            stage: FrontendStage::Signatures,
            source: 0,
            span: None,
            kind: "MissingSignatureDiagnostic".to_string(),
            detail: "signature recovery module had no reported source diagnostic".to_string(),
        });
        return census;
    }
    let (mut index, mut inline_bodies, mut default_arguments, mut source_map) = module.into_parts();

    for (raw_source, source) in reparse_sources.iter().enumerate() {
        if source.is_java() {
            continue;
        }
        let source_id = crate::fir::SourceFileId::from_raw(raw_source as u32);
        diags.set_file(raw_source as u32);
        let streamed_cache = crate::fir::StreamedModuleProjectionCache::default();
        let mut declaration_cursor = crate::fir::ActiveSourceCursor::new(source_id, &index);
        let mut sink = DiscardCheckedBodies { accepted: 0 };
        let mut body_session = crate::fir::BodyCheckSession::default();
        for body in inline_bodies.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        for body in default_arguments.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        let source_diagnostic_start = diags.diags.len();
        let mut source_failed = false;
        let mut source_rejected = false;
        source.visit_declaration_units(reparse_sources.features(), diags, |active_file, diags| {
            if source_failed {
                return;
            }
            let active = match declaration_cursor.bind_next(&active_file, source_id, &index) {
                Ok(active) => active,
                Err(error) => {
                    census.failures.push(FrontendFailure {
                        stage: FrontendStage::LocalSignatures,
                        source: raw_source as u32,
                        span: None,
                        kind: "DeclarationBinding".to_string(),
                        detail: format!("{error:?}"),
                    });
                    source_failed = true;
                    return;
                }
            };
            let work = match active.ordinary_body_work(&active_file, source_id, &index) {
                Ok(work) => work,
                Err(error) => {
                    census.failures.push(FrontendFailure {
                        stage: FrontendStage::LocalSignatures,
                        source: raw_source as u32,
                        span: None,
                        kind: "BodyEnumeration".to_string(),
                        detail: format!("{error:?}"),
                    });
                    source_failed = true;
                    return;
                }
            };
            for group in active_body_check_groups(work, &active_file, &active, &index) {
                let before = diags.diags.len();
                let Some(info) = check_body_group(
                    ActiveBodyGroup {
                        file: &active_file,
                        declarations: &active,
                        raw_source,
                        source: source_id,
                        group: &group,
                        streamed_cache: &streamed_cache,
                    },
                    &symbols,
                    &mut index,
                    diags,
                ) else {
                    let reported = diags.diags[before..]
                        .iter()
                        .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error);
                    let internal = reported
                        .is_some_and(|diagnostic| diagnostic.msg.starts_with("internal error:"));
                    census.failures.push(FrontendFailure {
                        stage: if internal {
                            FrontendStage::LocalSignatures
                        } else {
                            FrontendStage::Check
                        },
                        source: raw_source as u32,
                        span: reported.map(|diagnostic| diagnostic.span),
                        kind: "Rejected".to_string(),
                        detail: reported
                            .map(|diagnostic| diagnostic.msg.clone())
                            .unwrap_or_default(),
                    });
                    if internal {
                        source_failed = true;
                        return;
                    }
                    // An ordinary semantic rejection invalidates only this bounded body group.
                    // Keep binding and checking later declaration units so frontend diagnostics
                    // are complete; the successful emission path follows the same rule.
                    source_rejected = true;
                    continue;
                };
                for body in group.work {
                    if let Err(error) = crate::fir::check_and_dispatch_active_body_in_session(
                        crate::fir::BodyCheckUnit {
                            file: &active_file,
                            info: &info,
                            source: source_id,
                            index: &index,
                        },
                        &active,
                        body,
                        source_map.origins_mut(),
                        &mut inline_bodies,
                        &mut sink,
                        &mut body_session,
                    ) {
                        census.failures.push(FrontendFailure {
                            stage: FrontendStage::FirCheck,
                            source: raw_source as u32,
                            span: match &error {
                                crate::fir::CheckedBodyDriverFailure::Check(failure) => {
                                    failure.span
                                }
                                _ => None,
                            },
                            kind: match &error {
                                crate::fir::CheckedBodyDriverFailure::Check(failure) => {
                                    format!("{:?}", failure.kind)
                                }
                                other => format!("{other:?}"),
                            },
                            detail: format!("{error:?}"),
                        });
                    }
                }
            }
        });
        if !source_failed && !declaration_cursor.is_finished() {
            census.failures.push(FrontendFailure {
                stage: FrontendStage::LocalSignatures,
                source: raw_source as u32,
                span: None,
                kind: "UnconsumedHeaders".to_string(),
                detail: "declaration header stream was not consumed by source reparsing"
                    .to_string(),
            });
            source_failed = true;
        }
        if !source_failed && !source_rejected {
            if let Some(reported) = diags.diags[source_diagnostic_start..]
                .iter()
                .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
            {
                census.failures.push(FrontendFailure {
                    stage: FrontendStage::Check,
                    source: raw_source as u32,
                    span: Some(reported.span),
                    kind: "Rejected".to_string(),
                    detail: reported.msg.clone(),
                });
            }
        }
        for (_, body) in default_arguments.take_for_source(&index, source_id) {
            let owner = body.owner();
            crate::fir::CheckedBodySink::accept(&mut sink, owner, body);
        }
        diags.set_file(raw_source as u32);
        census.bodies += sink.accepted;
    }
    assert!(default_arguments.is_empty());
    census
}

#[cfg(test)]
mod tests;
