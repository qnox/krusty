//! kotlinc's `CONFLICTING_JVM_DECLARATIONS`: two declarations of one class or file share a JVM
//! signature. The representation passes find the clashes and the offset kotlinc reports each at;
//! this check reports them, in the order found.

use super::DeclarationClash;
use krusty::checker_registry::{Position, Reporter, SourceSpans};
use krusty::diag::names;

pub(super) fn check(clashes: &[DeclarationClash], reporter: &mut Reporter<'_>) {
    for clash in clashes {
        reporter.report(
            &SourceSpans::at(clash.span),
            names::CONFLICTING_JVM_DECLARATIONS,
            Position::Exact(clash.span),
            clash.message.clone(),
        );
    }
}
