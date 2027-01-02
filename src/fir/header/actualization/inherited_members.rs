//! Weak-incompatibility checks and inherited `expect`-member comparison for paired
//! `expect`/`actual` classifiers.

use super::super::*;
use super::{
    positional_type_parameters, type_shape_matches, ActualizationTypeBindings, ActualizedAlias,
    MatchScope, TypeParameterScope,
};

/// Weak incompatibilities and type-parameter-name disagreements discovered between non-`actual`
/// `override` members of `actual` classifiers and inherited `expect` members of their `expect`
/// supertypes.
pub(super) struct InheritedMemberIncompatibilities {
    pub(super) weak_incompatibilities:
        crate::fx_hash::HashMap<DeclarationId, WeakIncompatibilities>,
    pub(super) incompatible_members: crate::fx_hash::HashMap<DeclarationId, DeclarationId>,
}

/// Callbacks supplied by [`super::actualization`] to bucket members by coarse key, test overriding
/// within the shared actualization scope, and select matching candidates.
pub(super) struct InheritedMemberMatcher<FKey, FOverrides, FSelect> {
    pub(super) child_key: FKey,
    pub(super) overrides: FOverrides,
    pub(super) select_actual: FSelect,
}

/// The source classifiers whose members make up `expect`'s member scope: `expect` itself first,
/// then each supertype declared in this module, breadth first and each once.
fn expect_member_owners(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    expect: DeclarationId,
) -> Vec<DeclarationId> {
    let expect_classifier = |name: crate::types::TypeName| {
        let mut ordinary = None;
        for stub in headers.stubs.iter().filter(|stub| {
            stub.kind == DeclarationKind::Classifier
                && !stub.flags.has(DeclarationFlags::ACTUAL)
                && bindings.declaration_classifier(stub.id) == Some(name)
        }) {
            if stub.flags.has(DeclarationFlags::EXPECT) {
                return Some(stub.id);
            }
            ordinary.get_or_insert(stub.id);
        }
        ordinary
    };
    let mut owners = vec![expect];
    let mut next = 0;
    while next < owners.len() {
        let owner = owners[next];
        next += 1;
        let Some(HeaderDeclarationKind::Classifier {
            supertypes, base, ..
        }) = headers.syntax.declaration(owner).map(|value| value.kind)
        else {
            continue;
        };
        let Some(source) = headers
            .declarations
            .anchor(owner)
            .map(|anchor| anchor.source)
        else {
            continue;
        };
        for supertype in base
            .into_iter()
            .chain(headers.syntax.type_operands(supertypes).iter().copied())
        {
            let Some(declaration) = bindings
                .type_classifier(source, supertype)
                .and_then(expect_classifier)
            else {
                continue;
            };
            if !owners.contains(&declaration) {
                owners.push(declaration);
            }
        }
    }
    owners
}

/// `Some(true)` when both sides are properties and one is a `var` where the other is a `val`.
fn property_kinds_differ(
    headers: &StreamedHeaderModule,
    pair: ActualizedDeclarationPair,
) -> Option<bool> {
    let (
        HeaderDeclarationKind::Property {
            mutable: expect, ..
        },
        HeaderDeclarationKind::Property {
            mutable: actual, ..
        },
    ) = (
        headers.syntax.declaration(pair.expect)?.kind,
        headers.syntax.declaration(pair.actual)?.kind,
    )
    else {
        return None;
    };
    Some(expect != actual)
}

/// `Some(true)` when both sides are callables with as many value parameters and one of them is
/// named otherwise. Context parameters are not value parameters and are not compared.
fn parameter_names_differ(
    headers: &StreamedHeaderModule,
    pair: ActualizedDeclarationPair,
) -> Option<bool> {
    let (
        HeaderDeclarationKind::Callable {
            parameters: expect_parameters,
            ..
        },
        HeaderDeclarationKind::Callable {
            parameters: actual_parameters,
            ..
        },
    ) = (
        headers.syntax.declaration(pair.expect)?.kind,
        headers.syntax.declaration(pair.actual)?.kind,
    )
    else {
        return None;
    };
    let value_names = |parameters| {
        headers
            .syntax
            .parameters(parameters)
            .iter()
            .filter(|parameter| {
                parameter.context_kind == crate::types::ContextParameterKind::default()
            })
            .map(|parameter| parameter.name)
            .collect::<Vec<_>>()
    };
    let (expect, actual) = (
        value_names(expect_parameters),
        value_names(actual_parameters),
    );
    (expect.len() == actual.len()).then(|| expect != actual)
}

fn classifier_is_final(owner: &DeclarationStub) -> bool {
    !(owner.flags.has(DeclarationFlags::OPEN)
        || owner.flags.has(DeclarationFlags::ABSTRACT)
        || owner.flags.has(DeclarationFlags::SEALED)
        || owner.flags.has(DeclarationFlags::INTERFACE))
}

/// Whether the class a callable or property is declared in cannot be subclassed. A
/// declaration outside any class counts as final.
fn owner_is_final(headers: &StreamedHeaderModule, declaration: DeclarationId) -> Option<bool> {
    Some(
        headers
            .declarations
            .anchor(declaration)?
            .owner
            .and_then(|owner| headers.stub(owner))
            .is_none_or(classifier_is_final),
    )
}

/// `Some(true)` when the `actual` callable or property is visible otherwise than its `expect`
/// allows. Beside an `expect` class that is not final the two must be the same; elsewhere the
/// `actual` may be more visible, never less and never sideways (`protected` and `internal` are
/// not comparable).
fn visibility_differs(
    headers: &StreamedHeaderModule,
    pair: ActualizedDeclarationPair,
    expect_owner_is_final: Option<bool>,
) -> Option<bool> {
    use crate::types::Visibility::{Internal, PackagePrivate, Private, Protected, Public};
    let expect = headers.stub(pair.expect)?;
    let actual = headers.stub(pair.actual)?;
    if !matches!(
        expect.kind,
        DeclarationKind::Function | DeclarationKind::Property
    ) {
        return None;
    }
    // An `override` that writes no visibility has the visibility of what it overrides, which
    // the header does not know yet; only a written one is compared.
    let inherits = |stub: &DeclarationStub| {
        stub.flags.has(DeclarationFlags::OVERRIDE)
            && !stub.flags.has(DeclarationFlags::HAS_VISIBILITY_MODIFIER)
    };
    if inherits(expect) || inherits(actual) {
        return None;
    }
    let owner_is_final = match expect_owner_is_final {
        Some(is_final) => is_final,
        None => owner_is_final(headers, pair.expect)?,
    };
    let compatible = match (expect.visibility, actual.visibility) {
        (PackagePrivate, _) | (_, PackagePrivate) => return None,
        (expect, actual) if expect == actual => true,
        (_, Public) | (Private, _) => owner_is_final,
        (Internal | Protected | Public, _) => false,
    };
    Some(!compatible)
}

/// The two modalities of a paired `expect` and `actual` callable or property when its `expect`
/// does not allow the `actual`'s: it allows the same one, or an open `actual` of a final
/// `expect`. An `override` is open unless it is written `final` or its class cannot be
/// subclassed.
fn modality_differs(
    headers: &StreamedHeaderModule,
    pair: ActualizedDeclarationPair,
    expect_owner_is_final: Option<bool>,
) -> Option<(CallableModality, CallableModality)> {
    let modality = |declaration: DeclarationId, override_owner_final: Option<bool>| {
        let stub = headers.stub(declaration)?;
        if !matches!(
            stub.kind,
            DeclarationKind::Function | DeclarationKind::Property
        ) {
            return None;
        }
        let flags = stub.flags;
        let written_final =
            flags.has(DeclarationFlags::FINAL_MODIFIER) || flags.has(DeclarationFlags::FINAL);
        // A member of a class that cannot be subclassed is final, whatever it writes.
        Some(if flags.has(DeclarationFlags::ABSTRACT) {
            CallableModality::Abstract
        } else if written_final
            || match override_owner_final {
                Some(is_final) => is_final,
                None => owner_is_final(headers, declaration)?,
            }
        {
            CallableModality::Final
        } else if flags.has(DeclarationFlags::OVERRIDE) || flags.has(DeclarationFlags::OPEN) {
            CallableModality::Open
        } else {
            CallableModality::Final
        })
    };
    let (expect, actual) = (
        modality(pair.expect, expect_owner_is_final)?,
        modality(pair.actual, None)?,
    );
    (expect != actual && !(expect == CallableModality::Final && actual == CallableModality::Open))
        .then_some((expect, actual))
}

/// Whether an `actual` callable or property declares the result type its `expect` does.
///
/// The reference compiler pairs two declarations by their inputs and only then checks the rest
/// of them, so a pair whose result types differ is still a pair: the disagreement is reported
/// on the implementation and the `expect` stays actualized. Only a result both declarations
/// wrote is compared; one that is inferred or implicitly `Unit` says nothing the header can
/// prove.
/// `Some(true)` when both sides wrote a result type and the two are not the same type.
fn results_differ(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    aliases: &[ActualizedAlias],
    pair: ActualizedDeclarationPair,
) -> Option<bool> {
    let expect = headers.syntax.declaration(pair.expect)?;
    let actual = headers.syntax.declaration(pair.actual)?;
    let (expect_result, expect_type_parameters, actual_result, actual_type_parameters) =
        match (expect.kind, actual.kind) {
            (
                HeaderDeclarationKind::Callable {
                    result: HeaderResultType::Explicit(expect_result),
                    type_parameters: expect_type_parameters,
                    ..
                },
                HeaderDeclarationKind::Callable {
                    result: HeaderResultType::Explicit(actual_result),
                    type_parameters: actual_type_parameters,
                    ..
                },
            ) => (
                expect_result,
                expect_type_parameters,
                actual_result,
                actual_type_parameters,
            ),
            (
                HeaderDeclarationKind::Property {
                    declared_type: Some(expect_result),
                    type_parameters: expect_type_parameters,
                    ..
                },
                HeaderDeclarationKind::Property {
                    declared_type: Some(actual_result),
                    type_parameters: actual_type_parameters,
                    ..
                },
            ) => (
                expect_result,
                expect_type_parameters,
                actual_result,
                actual_type_parameters,
            ),
            _ => return None,
        };
    let own = headers
        .syntax
        .type_parameters(expect_type_parameters)
        .iter()
        .zip(headers.syntax.type_parameters(actual_type_parameters))
        .map(|(expect, actual)| (expect.name, actual.name))
        .collect::<Vec<_>>();
    let type_parameters = positional_type_parameters(headers, pair.expect, pair.actual, &own)?;
    let scope = MatchScope {
        bindings,
        expect: headers.declarations.anchor(pair.expect)?.source,
        candidate: headers.declarations.anchor(pair.actual)?.source,
        type_parameters: TypeParameterScope::Declared,
    };
    Some(!type_shape_matches(
        headers,
        expect_result,
        actual_result,
        &type_parameters,
        aliases,
        scope,
    ))
}

pub(super) fn weak_incompatibility_reasons(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    aliases: &[ActualizedAlias],
    pair: ActualizedDeclarationPair,
    expect_owner_is_final: Option<bool>,
) -> Vec<WeakIncompatibility> {
    let mut reasons = Vec::new();
    if let Some((expect, actual)) = modality_differs(headers, pair, expect_owner_is_final) {
        reasons.push(WeakIncompatibility::Modality { expect, actual });
    }
    if parameter_names_differ(headers, pair) == Some(true) {
        reasons.push(WeakIncompatibility::ParameterNames);
    }
    if property_kinds_differ(headers, pair) == Some(true) {
        reasons.push(WeakIncompatibility::PropertyKind);
    }
    if results_differ(headers, bindings, aliases, pair) == Some(true) {
        reasons.push(WeakIncompatibility::ReturnType);
    }
    if visibility_differs(headers, pair, expect_owner_is_final) == Some(true) {
        reasons.push(WeakIncompatibility::Visibility);
    }
    reasons
}

pub(super) fn collect_inherited_incompatibilities<K, FKey, FOverrides, FSelect>(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actualized_aliases: &[ActualizedAlias],
    pairs: &[ActualizedDeclarationPair],
    mut matcher: InheritedMemberMatcher<FKey, FOverrides, FSelect>,
) -> InheritedMemberIncompatibilities
where
    K: Eq + std::hash::Hash,
    FKey: FnMut(&DeclarationStub) -> Option<K>,
    FOverrides: FnMut(DeclarationId, DeclarationId) -> bool,
    FSelect: FnMut(&DeclarationStub, &[DeclarationId], TypeParameterScope) -> Option<DeclarationId>,
{
    let mut weak_incompatibilities = crate::fx_hash::HashMap::default();
    let mut incompatible_members = crate::fx_hash::HashMap::default();
    for &pair in pairs {
        let Some(expect_class_stub) = headers.stub(pair.expect) else {
            continue;
        };
        let Some(actual_class_stub) = headers.stub(pair.actual) else {
            continue;
        };
        if expect_class_stub.kind != DeclarationKind::Classifier
            || actual_class_stub.kind != DeclarationKind::Classifier
            || !actual_class_stub.flags.has(DeclarationFlags::ACTUAL)
        {
            continue;
        }
        let mut direct_actual_members = crate::fx_hash::HashMap::<_, Vec<DeclarationId>>::default();
        for child in headers.stubs.iter().filter(|stub| {
            headers
                .declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.owner == Some(pair.actual))
                && matches!(
                    stub.kind,
                    DeclarationKind::Function | DeclarationKind::Property
                )
                && !stub.flags.has(DeclarationFlags::ACTUAL)
        }) {
            if let Some(key) = (matcher.child_key)(child) {
                direct_actual_members.entry(key).or_default().push(child.id);
            }
        }
        if direct_actual_members.is_empty() {
            continue;
        }
        let expect_owners = expect_member_owners(headers, bindings, pair.expect);
        if expect_owners.len() <= 1 {
            continue;
        }
        let mut visible_expect = crate::fx_hash::HashMap::<_, Vec<DeclarationId>>::default();
        let mut inherited_expect = Vec::new();
        for (depth, owner) in expect_owners.into_iter().enumerate() {
            let mut owner_children = crate::fx_hash::HashMap::<_, Vec<&DeclarationStub>>::default();
            for child in headers.stubs.iter().filter(|stub| {
                headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(owner))
                    && matches!(
                        stub.kind,
                        DeclarationKind::Function | DeclarationKind::Property
                    )
                    && (depth == 0 || stub.visibility != crate::types::Visibility::Private)
            }) {
                if let Some(key) = (matcher.child_key)(child) {
                    owner_children.entry(key).or_default().push(child);
                }
            }
            for (key, children) in owner_children {
                let visible = visible_expect.entry(key).or_default();
                let non_overridden = children
                    .into_iter()
                    .filter(|child| {
                        !visible
                            .iter()
                            .any(|nearer| (matcher.overrides)(*nearer, child.id))
                    })
                    .collect::<Vec<_>>();
                for child in non_overridden {
                    visible.push(child.id);
                    if depth > 0 {
                        inherited_expect.push(child);
                    }
                }
            }
        }
        let expect_owner_is_final = Some(classifier_is_final(expect_class_stub));
        for child in inherited_expect {
            let Some(key) = (matcher.child_key)(child) else {
                continue;
            };
            let Some(candidates) = direct_actual_members.get(&key) else {
                continue;
            };
            if let Some(actual) =
                (matcher.select_actual)(child, candidates, TypeParameterScope::Declared)
            {
                let member_pair = ActualizedDeclarationPair {
                    expect: child.id,
                    actual,
                };
                let reasons = weak_incompatibility_reasons(
                    headers,
                    bindings,
                    actualized_aliases,
                    member_pair,
                    expect_owner_is_final,
                );
                if !reasons.is_empty() {
                    weak_incompatibilities.insert(
                        actual,
                        WeakIncompatibilities {
                            expect: child.id,
                            reasons,
                        },
                    );
                }
            } else if let Some(renamed) =
                (matcher.select_actual)(child, candidates, TypeParameterScope::Positional)
            {
                incompatible_members.insert(renamed, child.id);
            }
        }
    }
    InheritedMemberIncompatibilities {
        weak_incompatibilities,
        incompatible_members,
    }
}
