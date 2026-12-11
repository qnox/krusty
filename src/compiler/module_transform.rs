//! A transform of a whole checked module before any of it is lowered for the target.
//!
//! kotlinc runs an IR plugin over the module's IR, after every file is checked and before any
//! lowering. Pass 2 otherwise lowers and emits each source file as it is checked, so a module that
//! asks for a transform has its checked files kept until the transform has run, once, over all of
//! them. Without one, nothing is kept and nothing changes.

use crate::backend::CheckedBackendCallables;
use crate::diag::DiagSink;
use crate::fir::{ResolvedModuleIndex, SourceFileId};
use crate::fir_lower::DependencyInlineTemplates;
use crate::ir::IrFile;
use crate::resolve::PassTwoSymbols;
use crate::types::TypeName;

/// Whole-module context passed to a [`CheckedModuleTransform`].
pub struct ModuleTransformContext<'a> {
    pub(crate) symbols: &'a PassTwoSymbols,
    pub(crate) index: &'a ResolvedModuleIndex,
    pub(crate) dispatched_classes: &'a [TypeName],
    pub(crate) dependency_templates: Option<std::rc::Rc<dyn DependencyInlineTemplates>>,
}

/// One checked source file of the module a [`CheckedModuleTransform`] rewrites.
pub struct ModuleFile<'a> {
    pub source: SourceFileId,
    pub ir: &'a mut IrFile,
    /// What the backend is told about each dependency callable `ir` selects. A transform that
    /// makes `ir` call a callable the file did not select before records its fact here: the target
    /// emits a call only for a callable it has a fact for.
    pub callables: &'a mut CheckedBackendCallables,
}

/// Whether any file of the module expanded `function`, declared by `files[declaring]`, into a
/// caller, so that rewriting its body now would leave that caller holding the old one. A
/// transform refuses such a function. The answer is by the function's checked callable identity,
/// which every file shares: a caller in another file holds an imported copy of the template, under
/// a function id of its own.
pub fn inline_body_was_expanded(
    files: &[ModuleFile<'_>],
    declaring: usize,
    function: crate::ir::FunId,
) -> bool {
    let Some(callable) = files[declaring].ir.declared_callable(function) else {
        return false;
    };
    files
        .iter()
        .any(|file| file.ir.inline_template_was_expanded(callable))
}

/// Rewrites the checked IR of a module. A failure is reported to `diags`, and then nothing of the
/// module is lowered.
///
/// The transform runs after Pass 2 has expanded same-module inline calls, so it must not rewrite
/// the body of an inline function a caller expanded ([`inline_body_was_expanded`]):
/// that caller already holds the body it replaces.
pub trait CheckedModuleTransform {
    fn transform(
        &mut self,
        files: &mut [ModuleFile<'_>],
        context: &ModuleTransformContext<'_>,
        diags: &mut DiagSink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Artifact, Backend, CheckedIrFile};
    use crate::compilation_target::CompilationTarget;
    use crate::features::Session;
    use crate::libraries::EmptySymbolSource;
    use crate::source::SourceInput;
    use std::sync::Mutex;

    /// Records, in order, the events of a compilation: the transform's view of the module and each
    /// file lowered for the target.
    struct RecordingTarget<'e> {
        events: &'e Mutex<Vec<String>>,
    }

    impl Backend for RecordingTarget<'_> {
        type State = ();

        fn compilation_target(&self) -> CompilationTarget {
            CompilationTarget::Native
        }

        fn lower_ir_file(
            &self,
            file: CheckedIrFile<'_>,
            _state: &mut Self::State,
            _diags: &mut DiagSink,
        ) -> Vec<Artifact> {
            let stem = file.stems[file.source.raw() as usize].clone();
            self.events.lock().unwrap().push(format!("lowered {stem}"));
            Vec::new()
        }

        fn finalize(&self, _state: Self::State, _module_name: &str) -> Vec<Artifact> {
            Vec::new()
        }
    }

    struct Recording<'e> {
        events: &'e Mutex<Vec<String>>,
        stems: Vec<String>,
    }

    impl CheckedModuleTransform for Recording<'_> {
        fn transform(
            &mut self,
            files: &mut [ModuleFile<'_>],
            _context: &ModuleTransformContext<'_>,
            _diags: &mut DiagSink,
        ) {
            let seen = files
                .iter()
                .map(|file| {
                    let stem = &self.stems[file.source.raw() as usize];
                    format!(
                        "{stem}:{}:{}",
                        file.ir.functions.len(),
                        file.callables.declaring_classifiers().count()
                    )
                })
                .collect::<Vec<_>>();
            self.events
                .lock()
                .unwrap()
                .push(format!("transformed {}", seen.join(",")));
        }
    }

    fn analysis(
        sources: &[(&str, &str)],
        diags: &mut DiagSink,
    ) -> crate::frontend::StreamingSourceSetAnalysis {
        let inputs = sources
            .iter()
            .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
            .collect::<Vec<_>>();
        crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::new(
                CompilationTarget::Native,
                Box::new(EmptySymbolSource),
            ),
            &Session::new(crate::features::LangFeatures::new(), "app"),
            diags,
        )
        .into()
    }

    const SOURCES: [(&str, &str); 2] = [
        ("One", "package demo\nfun one(): Int = 1"),
        (
            "Two",
            "package demo\nfun two(): Int = 2\nfun three(): Int = 3",
        ),
    ];

    fn run(transform: bool) -> Vec<String> {
        let events = Mutex::new(Vec::new());
        let backend = RecordingTarget { events: &events };
        let mut diags = DiagSink::new();
        let analysis = analysis(&SOURCES, &mut diags);
        let stems = SOURCES.map(|(stem, _)| stem.to_string()).to_vec();
        let mut recording = Recording {
            events: &events,
            stems: stems.clone(),
        };
        super::super::emit_analyzed_transforming(
            analysis,
            &stems,
            &backend,
            transform.then_some(&mut recording as &mut dyn CheckedModuleTransform),
            &mut diags,
            &mut |_, _| {},
        );
        assert!(diags.diags.is_empty(), "{:#?}", diags.diags);
        events.into_inner().unwrap()
    }

    #[test]
    fn a_transform_runs_once_over_every_file_before_any_is_lowered() {
        assert_eq!(
            run(true),
            [
                "transformed One:1:0,Two:2:0".to_string(),
                "lowered One".to_string(),
                "lowered Two".to_string(),
            ]
        );
    }

    #[test]
    fn without_a_transform_each_file_is_lowered_as_it_is_checked() {
        assert_eq!(
            run(false),
            ["lowered One".to_string(), "lowered Two".to_string()]
        );
    }

    struct ExpandedBodies<'e> {
        found: &'e Mutex<Vec<String>>,
        stems: Vec<String>,
    }

    impl CheckedModuleTransform for ExpandedBodies<'_> {
        fn transform(
            &mut self,
            files: &mut [ModuleFile<'_>],
            _context: &ModuleTransformContext<'_>,
            _diags: &mut DiagSink,
        ) {
            for (index, file) in files.iter().enumerate() {
                for (function, declared) in file.ir.functions.iter().enumerate() {
                    if inline_body_was_expanded(files, index, function as crate::ir::FunId) {
                        self.found
                            .lock()
                            .unwrap()
                            .push(format!("{}:{}", self.stems[index], declared.name));
                    }
                }
            }
        }
    }

    #[test]
    fn a_transform_sees_which_inline_bodies_a_caller_in_any_file_already_expanded() {
        let sources = [
            (
                "Callee",
                "package demo\ninline fun used(): Int = 1\ninline fun unused(): Int = 2",
            ),
            ("Caller", "package demo\nfun call(): Int = used()"),
        ];
        let events = Mutex::new(Vec::new());
        let found = Mutex::new(Vec::new());
        let backend = RecordingTarget { events: &events };
        let mut diags = DiagSink::new();
        let analysis = analysis(&sources, &mut diags);
        let stems = sources.map(|(stem, _)| stem.to_string()).to_vec();
        let mut transform = ExpandedBodies {
            found: &found,
            stems: stems.clone(),
        };
        super::super::emit_analyzed_transforming(
            analysis,
            &stems,
            &backend,
            Some(&mut transform),
            &mut diags,
            &mut |_, _| {},
        );
        assert!(diags.diags.is_empty(), "{:#?}", diags.diags);
        // The callee's own file reports `used`, which only the other file expanded.
        assert_eq!(found.into_inner().unwrap(), ["Callee:used".to_string()]);
    }
}
