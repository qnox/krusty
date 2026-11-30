//! One worker-local Java stub overlay.
//!
//! Sibling Java sources are stubbed on every analysis so Kotlin can resolve them. The sources and
//! the classpath contents are usually unchanged between keystrokes, and generating the stubs lexes
//! every Java file. An exact match reinstalls the previous class bytes. The key is the classpath
//! content snapshot, not the path list: a jar replaced at the same path resolves different types.

use krusty::features::LangFeatures;
use krusty::jvm::classpath::Classpath;
use krusty::source::{SourceInput, SourceKind};

/// The last Java stub overlay installed in this worker.
#[derive(Default)]
pub(super) struct JavaStubMemo {
    ready: bool,
    snapshot: Option<krusty::jvm::classpath::content_snapshot::ClasspathContentSnapshot>,
    java_sources: Vec<String>,
    kotlin_fingerprint: u64,
    stubs: Vec<(String, Vec<u8>)>,
}

/// Lenient stubs of `java_sources` that can name classifiers declared by `kotlin_sources`.
///
/// A Java parameter written as a same-module Kotlin classifier is that classifier. Resolving the
/// Java text against the classpath alone leaves the name unresolved, and the Kotlin call reports
/// a type mismatch.
pub(crate) fn stub_java_beside_kotlin(
    java_sources: &[String],
    kotlin_sources: &[&str],
    features: &LangFeatures,
    classpath: &Classpath,
) -> Option<Vec<(String, Vec<u8>)>> {
    let inputs = kotlin_sources
        .iter()
        .copied()
        .map(krusty::frontend::SourceInput::kotlin)
        .collect::<Vec<_>>();
    let mut diagnostics = krusty::diag::DiagSink::new();
    let module =
        krusty::fir::stream_file_stub_inventory(&inputs, features, &mut diagnostics, |_, _, _| {});
    let classifiers = module
        .source_classifiers()
        .into_iter()
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    let world = krusty::jvm::java_stub::SourceModuleHeaderWorld {
        source_classifiers: &classifiers,
        classpath,
    };
    let java = java_sources
        .iter()
        .map(|source| (String::new(), source.clone()))
        .collect::<Vec<_>>();
    krusty::jvm::java_stub::stub_classes(&java, krusty::jvm::java_stub::StubMode::Lenient, &world)
}

fn kotlin_fingerprint(sources: &[&str]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sources.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
thread_local! {
    static JAVA_STUB_GENERATIONS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn reset_java_stub_generations() {
    JAVA_STUB_GENERATIONS.with(|count| count.set(0));
}

#[cfg(test)]
pub(super) fn java_stub_generations() -> u32 {
    JAVA_STUB_GENERATIONS.with(|count| count.get())
}

impl JavaStubMemo {
    /// Install stubs for `java_sources`. Returns whether the caller must clear the overlay.
    ///
    /// Kotlin files in `inputs` are the classifiers those stubs may name. A change to either set
    /// rebuilds the overlay.
    pub(super) fn install(
        &mut self,
        classpath: &Classpath,
        java_sources: &[String],
        inputs: &[SourceInput<'_>],
        features: &LangFeatures,
    ) -> bool {
        if java_sources.is_empty() {
            return false;
        }
        let kotlin_sources = inputs
            .iter()
            .filter(|input| input.kind == SourceKind::Kotlin)
            .map(|input| input.text)
            .collect::<Vec<_>>();
        let snapshot = classpath.content_snapshot();
        let kotlin_fingerprint = kotlin_fingerprint(&kotlin_sources);
        if self.ready
            && self.snapshot.as_ref() == Some(&snapshot)
            && self.java_sources == java_sources
            && self.kotlin_fingerprint == kotlin_fingerprint
        {
            classpath.set_stub_overlay(self.stubs.clone());
            return true;
        }
        let Some(stubs) =
            stub_java_beside_kotlin(java_sources, &kotlin_sources, features, classpath)
        else {
            self.ready = false;
            return false;
        };
        #[cfg(test)]
        JAVA_STUB_GENERATIONS.with(|count| count.set(count.get().saturating_add(1)));
        self.snapshot = Some(snapshot);
        self.java_sources = java_sources.to_vec();
        self.kotlin_fingerprint = kotlin_fingerprint;
        self.stubs = stubs.clone();
        self.ready = true;
        classpath.set_stub_overlay(stubs);
        true
    }
}
