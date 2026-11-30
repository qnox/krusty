//! Classifiers the header inventory publishes for a set of Kotlin sources.
//!
//! This is the one read of a Kotlin header. A parse error publishes none of that file's
//! classifiers. A top-level `Widget::class` is not a declaration of `Widget`.

use krusty::features::LangFeatures;
use krusty::source::SourceInput;
use krusty::types::{TypeName, Visibility};

pub(crate) fn published_classifiers(
    inputs: &[SourceInput<'_>],
    features: &LangFeatures,
) -> Vec<(TypeName, Visibility)> {
    let mut diagnostics = krusty::diag::DiagSink::new();
    let module =
        krusty::fir::stream_file_stub_inventory(inputs, features, &mut diagnostics, |_, _, _| {});
    module.source_classifiers()
}
