//! JVM target setup for standalone, in-process editor analysis.
//!
//! Compiler analysis itself accepts only the frontend's semantic-platform contract. This adapter
//! owns JDK discovery, the JVM provider, and the Java stubs an analysis resolves against the
//! module's Kotlin classifiers.

use krusty::features::LangFeatures;
use krusty::jvm::classpath::Classpath;
use krusty::source::{SourceInput, SourceKind};
use std::path::PathBuf;
use std::sync::Arc;

use crate::compiler_analysis::{self, SourceSetAnalysis};

pub(crate) fn analyze_standalone_source_inputs(inputs: &[SourceInput<'_>]) -> SourceSetAnalysis {
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(
        krusty::toolchain::jdk_modules().into_iter().collect(),
    ));
    compiler_analysis::analyze_source_inputs_with_features(
        inputs,
        krusty::frontend::PlatformProvider::jvm(krusty::jvm::jvm_libraries::JvmLibraries::new(
            classpath,
        )),
        &LangFeatures::new(),
    )
}

/// The last Java stub overlay installed for one worker.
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
    let classifiers =
        compiler_analysis::kotlin_classifiers_for_java_stubs(kotlin_sources, features);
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
    /// The classpath one analysis runs against. Without Java sources, or when they cannot be
    /// stubbed, that is `prepared`. Otherwise it is a classpath of its own over `paths` with the
    /// stubs installed: the prepared classpath is shared by every request and never written, and a
    /// classpath over the cached libraries costs milliseconds.
    ///
    /// Kotlin files in `inputs` are the classifiers those stubs may name. A change to those files
    /// or to the enabled language features rebuilds the stubs: a feature can make a Kotlin file
    /// fail to parse, and a parse error publishes none of that file's classifiers.
    pub(crate) fn classpath(
        &mut self,
        prepared: &Arc<Classpath>,
        paths: &[PathBuf],
        java_sources: &[String],
        inputs: &[SourceInput<'_>],
        features: &LangFeatures,
    ) -> Arc<Classpath> {
        if java_sources.is_empty() {
            return Arc::clone(prepared);
        }
        let kotlin_sources = inputs
            .iter()
            .filter(|input| input.kind == SourceKind::Kotlin)
            .map(|input| input.text)
            .collect::<Vec<_>>();
        let snapshot = prepared.content_snapshot();
        let overlay_fingerprint = overlay_fingerprint(&kotlin_sources, features);
        let reusable = self.ready
            && self.snapshot.as_ref() == Some(&snapshot)
            && self.java_sources == java_sources
            && self.overlay_fingerprint == overlay_fingerprint;
        if !reusable {
            let Some(stubs) =
                stub_java_beside_kotlin(java_sources, &kotlin_sources, features, prepared)
            else {
                self.ready = false;
                return Arc::clone(prepared);
            };
            #[cfg(test)]
            JAVA_STUB_GENERATIONS.with(|count| count.set(count.get().saturating_add(1)));
            self.snapshot = Some(snapshot);
            self.java_sources = java_sources.to_vec();
            self.overlay_fingerprint = overlay_fingerprint;
            self.stubs = stubs;
            self.ready = true;
        }
        let own = Classpath::new(paths.to_vec());
        own.prepare_for_source_analysis();
        own.set_stub_overlay(self.stubs.clone());
        Arc::new(own)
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
        let classpath = Arc::new(Classpath::empty());
        let mut memo = JavaStubMemo::default();
        reset_java_stub_generations();

        let mut disabled = LangFeatures::new();
        disabled.disable("ContextReceivers");
        let own = memo.classpath(
            &classpath,
            &[],
            std::slice::from_ref(&java),
            &inputs,
            &disabled,
        );
        assert!(
            !Arc::ptr_eq(&own, &classpath),
            "a request with Java sources analyzes on a classpath of its own"
        );
        assert!(
            own.class_exists("app/Box"),
            "the own classpath resolves the stubs"
        );
        assert!(
            !classpath.class_exists("app/Box"),
            "the prepared classpath is never written"
        );
        assert!(
            Arc::ptr_eq(
                &memo.classpath(&classpath, &[], &[], &inputs, &disabled),
                &classpath
            ),
            "without Java sources the prepared classpath is the one analyzed"
        );
        assert_eq!(java_stub_generations(), 1);
        assert!(
            constructor_descriptor(&memo.stubs, "(LItem;)V"),
            "a disabled context receiver drops Item, so the parameter keeps the written name"
        );

        let mut enabled = LangFeatures::new();
        enabled.enable("ContextReceivers");
        memo.classpath(
            &classpath,
            &[],
            std::slice::from_ref(&java),
            &inputs,
            &enabled,
        );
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
