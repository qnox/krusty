//! Portable test programs prepared for the JVM: the placeholders a program shared with Native
//! carries (`OPTIONAL_JVM_INLINE_ANNOTATION`) expand here for the JVM and in `native_backend` for
//! Native, one rule for both.

use krusty::conformance::{prepare_test_source, TestTarget};

/// `source` with its portable placeholders expanded for the JVM.
pub fn for_jvm(source: &str) -> String {
    prepare_test_source(source, TestTarget::Jvm)
}

/// `sources` (name, text) with each text expanded for the JVM.
pub fn files_for_jvm<'a>(sources: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
    sources
        .iter()
        .map(|(name, source)| (*name, for_jvm(source)))
        .collect()
}

/// The borrowed form of [`files_for_jvm`]'s result.
pub fn borrowed<'a>(prepared: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a str)> {
    prepared
        .iter()
        .map(|(name, source)| (*name, source.as_str()))
        .collect()
}
