//! kotlinc's `ACCIDENTAL_OVERRIDE_CLASH_BY_JVM_SIGNATURE`: a declaration takes the JVM signature of
//! a hidden renamed Java method.

use super::ClashSubject;
use crate::declaration_collisions::renamed_builtin_clashes::clashes;
use krusty::checker_registry::{Position, Reporter, SourceSpans};
use krusty::diag::{names, Span};

pub(super) fn check(subject: &ClashSubject<'_>, reporter: &mut Reporter<'_>) {
    for clash in clashes(subject.ir, &subject.slots) {
        let at = Span::new(clash.offset, clash.offset);
        reporter.report(
            &SourceSpans::at(at),
            names::ACCIDENTAL_OVERRIDE_CLASH_BY_JVM_SIGNATURE,
            Position::Exact(at),
            clash.message,
        );
    }
}
