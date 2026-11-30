//! Java stubs for one analysis, resolved against that analysis's Kotlin classifiers.
//!
//! Sibling Java sources are stubbed so Kotlin can resolve them. The sources and the classpath
//! contents are usually unchanged between keystrokes, and generating the stubs lexes every Java
//! file. An exact match reinstalls the previous class bytes. The key is the classpath content
//! snapshot, the Kotlin sources, and the enabled language features: a jar replaced at the same
//! path, or a feature that changes which classifiers those sources publish, resolves different
//! types.
//!
//! The inventory is a compiler pass. It lives here, with the rest of the analysis the worker asks
//! the compiler to run, rather than in the worker.

use krusty::features::LangFeatures;
use krusty::jvm::classpath::Classpath;
use krusty::source::{SourceInput, SourceKind};

/// The last Java stub overlay installed in this worker.
#[derive(Default)]
pub(crate) struct JavaStubMemo {
    ready: bool,
    snapshot: Option<krusty::jvm::classpath::content_snapshot::ClasspathContentSnapshot>,
    java_sources: Vec<String>,
    overlay_fingerprint: u64,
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

fn overlay_fingerprint(sources: &[&str], features: &LangFeatures) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sources.hash(&mut hasher);
    // `LangFeatures` stores the enabled names in a hash set. Sort them so the key follows the set,
    // not the set's iteration order.
    let mut names = features.iter().collect::<Vec<_>>();
    names.sort_unstable();
    names.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
thread_local! {
    static JAVA_STUB_GENERATIONS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_java_stub_generations() {
    JAVA_STUB_GENERATIONS.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn java_stub_generations() -> u32 {
    JAVA_STUB_GENERATIONS.with(|count| count.get())
}

impl JavaStubMemo {
    /// Install stubs for `java_sources`. Returns whether the caller must clear the overlay.
    ///
    /// Kotlin files in `inputs` are the classifiers those stubs may name. A change to those files
    /// or to the enabled language features rebuilds the overlay: a feature can make a Kotlin file
    /// fail to parse, and a parse error publishes none of that file's classifiers.
    pub(crate) fn install(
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
        let overlay_fingerprint = overlay_fingerprint(&kotlin_sources, features);
        if self.ready
            && self.snapshot.as_ref() == Some(&snapshot)
            && self.java_sources == java_sources
            && self.overlay_fingerprint == overlay_fingerprint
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
        self.overlay_fingerprint = overlay_fingerprint;
        self.stubs = stubs.clone();
        self.ready = true;
        classpath.set_stub_overlay(stubs);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A context receiver is a parse error until `ContextReceivers` is on, and a parse error drops
    /// the whole Kotlin file from the classifier inventory. The next request can enable the
    /// feature without changing the sources; the Java parameter must then be that classifier.
    #[test]
    fn a_language_feature_change_rebuilds_stubs_that_name_a_kotlin_classifier() {
        let kotlin = "package app\ninterface Item\ncontext(String)\nfun noted() {}\n";
        let java = "package app;\npublic class Box { public Box(Item item) {} }\n".to_string();
        let inputs = [SourceInput::kotlin(kotlin)];
        let classpath = Classpath::empty();
        let mut memo = JavaStubMemo::default();
        reset_java_stub_generations();

        let mut disabled = LangFeatures::new();
        disabled.disable("ContextReceivers");
        assert!(memo.install(&classpath, std::slice::from_ref(&java), &inputs, &disabled));
        assert_eq!(java_stub_generations(), 1);
        assert!(
            constructor_descriptor(&memo.stubs, "(LItem;)V"),
            "a disabled context receiver drops Item, so the parameter keeps the written name"
        );

        let mut enabled = LangFeatures::new();
        enabled.enable("ContextReceivers");
        assert!(memo.install(&classpath, std::slice::from_ref(&java), &inputs, &enabled));
        assert_eq!(
            java_stub_generations(),
            2,
            "the same sources under another feature set are a different overlay"
        );
        assert!(
            constructor_descriptor(&memo.stubs, "(Lapp/Item;)V"),
            "Item is the Kotlin classifier once context receivers parse"
        );
    }

    fn constructor_descriptor(stubs: &[(String, Vec<u8>)], descriptor: &str) -> bool {
        let Some(bytes) = stubs
            .iter()
            .find(|(name, _)| name == "app/Box")
            .map(|(_, bytes)| bytes)
        else {
            return false;
        };
        krusty::jvm::classreader::parse_class(bytes)
            .ok()
            .is_some_and(|class| class.method("<init>", descriptor).is_some())
    }
}
