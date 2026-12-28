//! Lowering one source, or one file of a source set, through the frontend and the common FIR sink
//! into the `IrFile` a lowering test inspects. Built for this crate's tests and, under the
//! `test-support` feature, for the backend crates' tests.

use crate::features::Session;
use crate::fir::{DeclarationId, FirBody};
use crate::ir::IrFile;

#[cfg(test)]
pub(crate) fn lower_single_source(source: &str, stem: &str) -> IrFile {
    lower_single_source_with_platform(source, stem, Box::new(crate::libraries::EmptySymbolSource))
}

pub fn lower_single_source_with_jvm_stdlib(source: &str, stem: &str) -> IrFile {
    lower_with_jvm_stdlib_into(source, stem, IrFile::default())
}

/// [`lower_single_source_with_jvm_stdlib`] into `ir`, which carries the backend's lowering choices.
pub(crate) fn lower_with_jvm_stdlib_into(source: &str, stem: &str, ir: IrFile) -> IrFile {
    lower_single_source_into(source, stem, jvm_stdlib_platform(), ir)
}

pub fn lower_single_source_with_platform(
    source: &str,
    stem: &str,
    platform: Box<dyn crate::libraries::SemanticPlatform>,
) -> IrFile {
    lower_single_source_into(source, stem, platform, IrFile::default())
}

/// [`lower_single_source_with_platform`], then the counted-loop and range-membership realization
/// the backend handoff runs, under `policy`, with the facts of the declarations the file selects.
pub fn lower_and_realize_counted_loops(
    source: &str,
    stem: &str,
    platform: Box<dyn crate::libraries::SemanticPlatform>,
    policy: crate::backend::counted_loops::CountedLoopPolicy,
) -> IrFile {
    lower_and_realize_counted_loops_then(source, stem, platform, policy, |_, _| {})
}

/// [`lower_and_realize_counted_loops`], then `then` with the same declaration facts.
pub(crate) fn lower_and_realize_counted_loops_then(
    source: &str,
    stem: &str,
    platform: Box<dyn crate::libraries::SemanticPlatform>,
    policy: crate::backend::counted_loops::CountedLoopPolicy,
    then: impl FnOnce(&mut IrFile, &crate::backend::CheckedBackendCallables),
) -> IrFile {
    lower_single_source_then(
        source,
        stem,
        platform,
        IrFile::default(),
        |ir, symbols, index| {
            ir.range_runtime = symbols.range_runtime();
            let module = crate::backend::BackendModuleFacts::from_resolved_index(index)
                .expect("backend facts of the lowered module");
            let classifiers = crate::backend::CheckedBackendClassifiers::new(
                &module,
                symbols.semantic_platform(),
            );
            let callables =
                crate::backend::CheckedBackendCallables::freeze_with_class_declarations(
                    ir,
                    symbols.semantic_platform(),
                    &classifiers,
                )
                .expect("dependency facts of the lowered file");
            crate::backend::counted_loops::realize(ir, &callables, &classifiers, policy);
            then(ir, &callables);
        },
    )
}

/// [`lower_and_realize_counted_loops`] over the JVM stdlib.
pub fn lower_and_realize_counted_loops_with_jvm_stdlib(
    source: &str,
    stem: &str,
    policy: crate::backend::counted_loops::CountedLoopPolicy,
) -> IrFile {
    lower_and_realize_counted_loops(source, stem, jvm_stdlib_platform(), policy)
}

pub(crate) fn jvm_stdlib_platform() -> Box<dyn crate::libraries::SemanticPlatform> {
    let mut classpath = crate::toolchain::classpath_jars_for("// WITH_STDLIB");
    if let Some(jdk) = crate::toolchain::jdk_modules() {
        classpath.push(jdk);
    }
    Box::new(
        crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
            crate::jvm::classpath::Classpath::new(classpath),
        ))
        .expect("JVM provider initialization"),
    )
}

fn lower_single_source_into(
    source: &str,
    stem: &str,
    platform: Box<dyn crate::libraries::SemanticPlatform>,
    ir: IrFile,
) -> IrFile {
    lower_single_source_then(source, stem, platform, ir, |_, _, _| {})
}

fn lower_single_source_then(
    source: &str,
    stem: &str,
    platform: Box<dyn crate::libraries::SemanticPlatform>,
    mut ir: IrFile,
    finish: impl FnOnce(
        &mut IrFile,
        &crate::frontend::FrontendSymbols,
        &crate::fir::ResolvedModuleIndex,
    ),
) -> IrFile {
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &[crate::source::SourceInput::kotlin(source).with_file_stem(stem)],
        crate::frontend::PlatformProvider::jvm(platform),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.take().expect("Pass 1 must finalize");
    let ordinary =
        streamed.ordinary_body_work(&analysis.files[0], crate::fir::SourceFileId::from_raw(0));
    let (mut index, mut inline_bodies, mut default_arguments, mut sources) =
        streamed.module.into_parts();
    let retained_inline_count = inline_bodies.len();
    crate::resolve::publish_checked_local_signatures(
        &analysis.files[0],
        crate::fir::SourceFileId::from_raw(0),
        &analysis.symbols,
        analysis.types[0].as_ref().expect("checked type info"),
        &mut index,
    )
    .expect("checked local signatures");
    let mut sink =
        super::CommonIrBodySink::new(&index, crate::fir::SourceFileId::from_raw(0), &mut ir)
            .unwrap();
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    let source = crate::fir::SourceFileId::from_raw(0);
    let mut cursor = crate::fir::ActiveSourceCursor::new(source, &index);
    let active = cursor
        .bind_next(&analysis.files[0], source, &index)
        .expect("single-source lowering must bind the live parser arena");
    assert!(
        cursor.is_finished(),
        "single-source parser binding is complete"
    );
    let mut session = crate::fir::BodyCheckSession::default();
    for work in ordinary {
        let mut indexed_sink = sink.indexed(&index);
        crate::fir::check_and_dispatch_active_body_in_session(
            crate::fir::BodyCheckUnit {
                file: &analysis.files[0],
                info: analysis.types[0].as_ref().expect("checked type info"),
                source: crate::fir::SourceFileId::from_raw(0),
                index: &index,
            },
            &active,
            work,
            sources.origins_mut(),
            &mut inline_bodies,
            &mut indexed_sink,
            &mut session,
        )
        .unwrap();
    }
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    let backend_module_facts = crate::backend::BackendModuleFacts::from_resolved_index(&index)
        .expect("backend facts of the lowered module");
    let backend_classifiers = crate::backend::CheckedBackendClassifiers::new(
        &backend_module_facts,
        analysis.symbols.semantic_platform(),
    );
    if let Err(error) = sink.finish(&index, |classifier| {
        crate::backend::BackendClassifierSource::redeclared_dependency_module(
            &backend_classifiers,
            classifier,
        )
        .is_some()
    }) {
        panic!(
            "common FIR sink failed: {error:?}; callable realizations={:?}; declarations={:?}",
            ir.checked_callable_functions,
            (0..index.declaration_count())
                .map(|raw| {
                    let declaration = DeclarationId::from_raw(raw as u32);
                    (
                        declaration,
                        index.declaration_anchor(declaration),
                        index.declaration_header(declaration),
                        index
                            .callable_for_declaration(declaration)
                            .and_then(|callable| index.callable_name(callable.id)),
                    )
                })
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(inline_bodies.len(), retained_inline_count);
    finish(&mut ir, &analysis.symbols, &index);
    ir
}

pub fn lower_source_from_set(sources: &[(&str, &str)], active_source: usize) -> IrFile {
    lower_source_from_set_with_inlining(
        sources,
        active_source,
        crate::ir::SameModuleInlining::ExpandInIr,
    )
}

pub fn lower_source_from_set_with_inlining(
    sources: &[(&str, &str)],
    active_source: usize,
    inlining: crate::ir::SameModuleInlining,
) -> IrFile {
    #[derive(Default)]
    struct DeferredBodies(Vec<(crate::fir::BodyOwnerId, FirBody)>);

    impl crate::fir::CheckedBodySink for DeferredBodies {
        fn accept_finalized(&mut self, owner: crate::fir::BodyOwnerId, body: FirBody) {
            self.0.push((owner, body));
        }
    }

    let inputs = sources
        .iter()
        .map(|(source, stem)| crate::source::SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.take().expect("Pass 1 must finalize");
    let source_id = crate::fir::SourceFileId::from_raw(
        u32::try_from(active_source).expect("source-set test source index fits u32"),
    );
    let ordinary = streamed.ordinary_body_work(&analysis.files[active_source], source_id);
    let (mut index, inline_bodies, mut default_arguments, mut source_map) =
        streamed.module.into_parts();
    for (source_index, (file, info)) in analysis.files.iter().zip(analysis.types.iter()).enumerate()
    {
        let source = crate::fir::SourceFileId::from_raw(
            u32::try_from(source_index).expect("source-set test source index fits u32"),
        );
        crate::resolve::publish_checked_local_signatures(
            file,
            source,
            &analysis.symbols,
            info.as_ref().expect("checked type info"),
            &mut index,
        )
        .expect("checked local signatures");
    }
    let mut ir = IrFile::default();
    ir.set_same_module_inlining(inlining);
    let mut sink = super::CommonIrBodySink::new(&index, source_id, &mut ir).unwrap();
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    for work in ordinary {
        let mut deferred = DeferredBodies::default();
        crate::fir::check_and_dispatch_body(
            crate::fir::BodyCheckUnit {
                file: &analysis.files[active_source],
                info: analysis.types[active_source]
                    .as_ref()
                    .expect("checked type info"),
                source: source_id,
                index: &index,
            },
            work,
            source_map.origins_mut(),
            &mut crate::fir::InlineBodyStore::default(),
            &mut deferred,
        )
        .unwrap();
        for (owner, body) in deferred.0 {
            sink.accept_streamed_body(&index, &inline_bodies, owner, body)
                .unwrap();
        }
    }
    sink.accept_inline_bodies(&index, &inline_bodies).unwrap();
    sink.accept_default_arguments(&index, &inline_bodies, &mut default_arguments)
        .unwrap();
    let backend_module_facts = crate::backend::BackendModuleFacts::from_resolved_index(&index)
        .expect("backend facts of the lowered module");
    let backend_classifiers = crate::backend::CheckedBackendClassifiers::new(
        &backend_module_facts,
        analysis.symbols.semantic_platform(),
    );
    sink.finish(&index, |classifier| {
        crate::backend::BackendClassifierSource::redeclared_dependency_module(
            &backend_classifiers,
            classifier,
        )
        .is_some()
    })
    .unwrap();
    ir
}
