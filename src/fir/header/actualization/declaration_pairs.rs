//! Visibility and source modifiers of matched expect and actual declarations.

use super::*;

pub(super) fn unmarked_actuals(
    headers: &StreamedHeaderModule,
    pairs: &[ActualizedDeclarationPair],
) -> Vec<DeclarationId> {
    // Only a TOP-LEVEL implementation can be reported this way: the `actual` a member writes is
    // recorded on the member itself, which compact headers do not carry a flag for, so a member
    // pair says nothing about its modifier here.
    pairs
        .iter()
        .filter(|pair| {
            headers
                .declarations
                .anchor(pair.actual)
                .is_some_and(|anchor| anchor.owner.is_none())
                && headers
                    .stubs
                    .iter()
                    .find(|stub| stub.id == pair.actual)
                    .is_some_and(|stub| !stub.flags.has(DeclarationFlags::ACTUAL))
        })
        .map(|pair| pair.actual)
        .collect()
}
