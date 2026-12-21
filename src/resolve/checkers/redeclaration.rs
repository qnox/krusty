//! `REDECLARATION`: declarations of one scope that share a name.
//!
//! kotlinc reports every declaration of the group, not only the later ones, at the identifier that
//! names it. A message lists the whole group, the declaration itself included, in source order.

use super::{ConflictGroup, Reporter};
use crate::checker_registry::{Position, SourceSpans};
use crate::diag::names;

pub(super) fn check(group: &ConflictGroup, reporter: &mut Reporter<'_>) {
    let message = crate::diagnostic_wording::redeclaration(
        group
            .declarations
            .iter()
            .map(|declaration| &declaration.display),
    );
    for declaration in &group.declarations {
        let spans = SourceSpans {
            name: Some(declaration.name),
            ..SourceSpans::at(declaration.name)
        };
        reporter.report(
            &spans,
            names::REDECLARATION,
            Position::DeclarationName,
            message.clone(),
        );
    }
}
