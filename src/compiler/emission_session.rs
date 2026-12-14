//! Target emission across separately analyzed source modules.
//!
//! Kotlin module boundaries are frontend boundaries: each module is analyzed against dependency
//! metadata produced by earlier modules. A target program can have a longer lifetime. Native links
//! every module's objects, while Wasm assembles one module and therefore must retain one backend
//! state until the complete source-module graph has been lowered. This session owns that lifetime
//! without flattening source modules into one analysis. A target that emits dependency support
//! lowers no module until `finish`, so that support closes over every module's uses at once.

use super::{emit_analyzed_into, Artifact, Backend};
use crate::backend::DependencyMetadata;
use crate::diag::{DiagSink, Span};
use crate::frontend::StreamingSourceSetAnalysis;

/// One source module's dependency metadata, kept distinct so its origin and friend policy can be
/// preserved when a later module selects its libraries.
#[derive(Debug, Eq, PartialEq)]
pub struct EmittedDependencyModule {
    name: String,
    artifacts: Vec<Artifact>,
}

impl EmittedDependencyModule {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn artifacts(&self) -> &[Artifact] {
        &self.artifacts
    }

    pub fn into_artifacts(self) -> Vec<Artifact> {
        self.artifacts
    }
}

/// One target backend state fed by a sequence of independently analyzed source modules.
pub struct EmissionSession<'a, B: Backend> {
    backend: &'a B,
    state: Option<B::State>,
    dependency_support: super::dependency_body_emission::DependencySupportState,
    target_artifacts: Vec<Artifact>,
    /// Checked modules whose target emission waits until every module is checked.
    checked: Vec<super::target_emission::CheckedModule>,
    failed: bool,
}

impl<'a, B: Backend> EmissionSession<'a, B> {
    pub fn new(backend: &'a B) -> Self {
        Self {
            backend,
            state: Some(B::State::default()),
            dependency_support: Default::default(),
            target_artifacts: Vec::new(),
            checked: Vec::new(),
            failed: false,
        }
    }

    fn preflight_module<M: DependencyMetadata>(
        &mut self,
        metadata: &M,
        diags: &mut DiagSink,
    ) -> bool {
        let target = self.backend.compilation_target();
        if metadata.compilation_target() != target {
            diags.error(
                Span::new(0, 0),
                format!(
                    "internal error: dependency metadata for {:?} cannot describe a {target:?} target module",
                    metadata.compilation_target()
                ),
            );
            self.failed = true;
            return false;
        }
        if self.failed {
            diags.error(
                Span::new(0, 0),
                "internal error: cannot emit another module after this target emission session failed",
            );
            return false;
        }
        true
    }

    fn finish_module<M: DependencyMetadata>(
        &mut self,
        module_name: String,
        metadata: &M,
        metadata_state: M::State,
        outputs: Vec<Artifact>,
        checked: Option<super::target_emission::CheckedModule>,
        diags: &mut DiagSink,
    ) -> Option<EmittedDependencyModule> {
        if diags.has_errors() {
            self.failed = true;
            return None;
        }
        metadata.check_module(&metadata_state, diags);
        if diags.has_errors() {
            self.failed = true;
            return None;
        }
        self.target_artifacts.extend(outputs);
        self.checked.extend(checked);
        Some(EmittedDependencyModule {
            artifacts: metadata.finalize(metadata_state, &module_name),
            name: module_name,
        })
    }

    /// Lower one source module into the retained target state, or keep its checked files for
    /// `finish` when the target emits dependency support, and emit its dependency metadata from
    /// the same checked files. The metadata state is intentionally fresh for this call.
    pub fn emit_module<M: DependencyMetadata>(
        &mut self,
        analysis: impl Into<StreamingSourceSetAnalysis>,
        stems: &[String],
        metadata: &M,
        diags: &mut DiagSink,
    ) -> Option<EmittedDependencyModule> {
        let analysis = analysis.into();
        let module_name = analysis.session().module_name().to_owned();
        if !self.preflight_module(metadata, diags) {
            return None;
        }

        let mut metadata_state = M::State::default();
        let state = self
            .state
            .as_mut()
            .expect("an unfinished emission session retains its backend state");
        let mut outputs = Vec::new();
        let checked = emit_analyzed_into(
            analysis,
            stems,
            &mut super::TargetEmission {
                backend: self.backend,
                state,
                dependency_support: &mut self.dependency_support,
            },
            diags,
            super::PassTwoHooks {
                retains_module: false,
                writes_dependency_klib_ir: metadata.writes_klib_ir(),
                before_target: Some(&mut |file, diags| {
                    file.dependency_exports =
                        metadata.record_ir_file(file, &mut metadata_state, diags);
                }),
                checked_bodies: None,
                artifacts: &mut |_, artifact| outputs.push(artifact),
            },
        )
        .map(|(module, _)| module);
        self.finish_module(
            module_name,
            metadata,
            metadata_state,
            outputs,
            checked,
            diags,
        )
    }

    /// [`Self::emit_module`], running `observer` over Pass 2's checked bodies and applying the
    /// built [`super::CheckedModuleTransform`] before recording dependency metadata or retaining
    /// the module for `finish`.
    pub(crate) fn emit_module_with_observer<M, O, T, F>(
        &mut self,
        analysis: impl Into<StreamingSourceSetAnalysis>,
        stems: &[String],
        metadata: &M,
        mut observer: O,
        into_transform: F,
        diags: &mut DiagSink,
    ) -> Option<EmittedDependencyModule>
    where
        M: DependencyMetadata,
        O: super::CheckedBodyObserver,
        T: super::CheckedModuleTransform,
        F: FnOnce(O) -> T,
    {
        let analysis = analysis.into();
        let module_name = analysis.session().module_name().to_owned();
        if !self.preflight_module(metadata, diags) {
            return None;
        }

        let mut metadata_state = M::State::default();
        let state = self
            .state
            .as_mut()
            .expect("an unfinished emission session retains its backend state");
        let mut outputs = Vec::new();
        let retained = emit_analyzed_into(
            analysis,
            stems,
            &mut super::TargetEmission {
                backend: self.backend,
                state,
                dependency_support: &mut self.dependency_support,
            },
            diags,
            super::PassTwoHooks {
                retains_module: true,
                writes_dependency_klib_ir: metadata.writes_klib_ir(),
                before_target: None,
                checked_bodies: Some(&mut observer),
                artifacts: &mut |_, artifact| outputs.push(artifact),
            },
        );
        let checked = if let Some((mut module, index)) = retained.filter(|_| !diags.has_errors()) {
            let mut transform = into_transform(observer);
            module.transform(
                &mut transform,
                &index,
                &self.backend.dispatched_dependency_classes(),
                self.backend.same_module_inlining(),
                self.backend.expands_dependency_inline_calls(),
                diags,
            );
            if !diags.has_errors() {
                module.observe_metadata(metadata, &mut metadata_state, diags);
            }
            Some(module)
        } else {
            None
        };
        self.finish_module(
            module_name,
            metadata,
            metadata_state,
            outputs,
            checked,
            diags,
        )
    }

    /// Validate and finalize the one target program after every source module has been supplied.
    pub fn finish(mut self, module_name: &str, diags: &mut DiagSink) -> Vec<Artifact> {
        if self.failed || diags.has_errors() {
            return Vec::new();
        }
        let mut state = self
            .state
            .take()
            .expect("an unfinished emission session retains its backend state");
        // Every module is checked: emit the program's dependency support once, then each module's
        // files in the order the modules arrived.
        let mut target = super::TargetEmission {
            backend: self.backend,
            state: &mut state,
            dependency_support: &mut self.dependency_support,
        };
        let target_artifacts = &mut self.target_artifacts;
        super::target_emission::emit_program(
            std::mem::take(&mut self.checked),
            &mut target,
            diags,
            &mut |_, artifact| target_artifacts.push(artifact),
        );
        if diags.has_errors() {
            return Vec::new();
        }
        self.backend.check_module(&state, diags);
        if diags.has_errors() {
            return Vec::new();
        }
        self.target_artifacts
            .extend(self.backend.finalize(state, module_name));
        self.target_artifacts
    }
}

#[cfg(test)]
mod tests;
