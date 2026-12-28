//! `REDECLARATION`: declarations of one scope that share a name.
//!
//! kotlinc reports every declaration of the group, not only the later ones, at the identifier that
//! names it. A message lists the group in source order, the declaration itself included or not as
//! the group's [`GroupListing`] says.

use super::{ConflictGroup, GroupListing, Reporter};
use crate::checker_registry::{Position, SourceSpans};
use crate::diag::names;

pub(super) fn check(group: &ConflictGroup, reporter: &mut Reporter<'_>) {
    for (position, declaration) in group.declarations.iter().enumerate() {
        let listed = group
            .declarations
            .iter()
            .enumerate()
            .filter(|(other, _)| group.listing == GroupListing::EveryMember || *other != position)
            .map(|(_, listed)| &listed.display);
        let spans = SourceSpans {
            name: Some(declaration.name),
            ..SourceSpans::at(declaration.name)
        };
        reporter.report(
            &spans,
            names::REDECLARATION,
            Position::DeclarationName,
            crate::diagnostic_wording::redeclaration(listed),
        );
    }
}
