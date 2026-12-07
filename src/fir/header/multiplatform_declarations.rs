//! Multiplatform header facts recorded while the declaration modifiers are in scope.

use super::*;

pub(super) fn record(
    file: &File,
    declaration: crate::ast::DeclId,
    stub: &mut DeclarationStub,
    expect_keywords: &mut Vec<(DeclarationId, Span)>,
) {
    if let Some(expect) = file
        .expect_decls
        .iter()
        .find(|expect| expect.declaration == declaration)
    {
        stub.flags = stub.flags.with(DeclarationFlags::EXPECT, true);
        expect_keywords.push((stub.id, expect.keyword));
    }
    // The mirror of the `expect` keyword: the parser records which declaration WROTE `actual`,
    // including a classifier hoisted out of a body, which carries the modifier only when it
    // wrote one itself. Nothing later can recover it — the keyword is gone by then, and the
    // shape a declaration happens to have says nothing about whether it claimed to implement
    // anything.
    if file.actual_decls.contains(&declaration) {
        stub.flags = stub.flags.with(DeclarationFlags::ACTUAL, true);
    }
}

/// An expect secondary constructor declares a signature and has no delegation or executable
/// body. The primary constructor still carries the property declarations of an expect classifier
/// that emits its own metadata, such as an optional expectation.
pub(super) fn retain_expect_constructor_signatures(
    stubs: &mut [DeclarationStub],
    declarations: &DeclarationIds,
    expect_keywords: &[(DeclarationId, Span)],
) {
    if expect_keywords.is_empty() {
        return;
    }
    let expects = expect_keywords
        .iter()
        .map(|(declaration, _)| *declaration)
        .collect::<crate::fx_hash::HashSet<_>>();
    for stub in stubs.iter_mut().filter(|stub| {
        stub.kind == DeclarationKind::Constructor
            && declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.sibling != 0)
    }) {
        let parent = |declaration| {
            declarations
                .anchor(declaration)
                .and_then(|anchor| anchor.owner)
        };
        if std::iter::successors(parent(stub.id), |&owner| parent(owner))
            .any(|owner| expects.contains(&owner))
        {
            stub.body = None;
        }
    }
}
