//! kotlinc's `CONFLICTING_INHERITED_JVM_DECLARATIONS`: inherited platform declarations clash.

use super::ClashSubject;
use crate::declaration_collisions::inherited_signature_diagnostics::{clashes, SlotClashKind};
use krusty::checker_registry::Reporter;
use krusty::diag::{names, Span};

pub(super) fn check(subject: &ClashSubject<'_>, reporter: &mut Reporter<'_>) {
    for clash in clashes(subject.ir, &subject.slots) {
        if clash.kind == SlotClashKind::ConflictingInherited {
            let at = Span::new(clash.offset, clash.offset);
            reporter.report_at(
                at,
                names::CONFLICTING_INHERITED_JVM_DECLARATIONS,
                clash.message,
            );
        }
    }
}
