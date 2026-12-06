//! Classifier selection contributed by an expression or type position's expected type.
//!
//! This module owns only the additional classifier-scope rung. Value/property selection stays in
//! the ordinary checker so it records the same semantic targets as explicitly qualified source.

use crate::symbol_resolver::InheritedNestedClassifier;
use crate::symbol_resolver::{direct_supertypes, inherited_nested_classifier_name};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

pub(super) fn expected_nested_classifier(
    source: &dyn SymbolSource,
    expected: Ty,
    name: &str,
) -> InheritedNestedClassifier {
    let Some(root) = expected.non_null().obj_internal() else {
        return InheritedNestedClassifier::NotFound;
    };
    inherited_nested_classifier_name(
        name,
        vec![root],
        |owner| {
            direct_supertypes(source, Ty::obj_name(owner))
                .into_iter()
                .filter_map(Ty::obj_internal)
                .collect()
        },
        |candidate: TypeName| source.classifier(candidate).is_some(),
    )
}

/// Type positions can see nested subtypes of a sealed contextual classifier. An enclosing
/// classifier also contributes a scope when it is a sealed supertype of the contextual type.
/// Value positions use `expected_nested_classifier` and also admit static values.
pub(super) fn contextual_test_classifier(
    source: &dyn SymbolSource,
    expected: Ty,
    name: &str,
    has_extra_bounds: impl Fn(Ty) -> bool,
) -> Option<TypeName> {
    use crate::types::{type_name_nested_child, ClassifierDeclarationName};

    if std::env::var_os("KRUSTY_TRACE_CONTEXTUAL_TYPES").is_some() {
        eprintln!("contextual lookup {name}: expected {expected:?}");
    }
    let expected = definite_contextual_type(
        source,
        expected,
        &has_extra_bounds,
        &mut crate::fx_hash::HashSet::default(),
    )?;
    let mut scope = expected.obj_internal()?;
    let mut visited = crate::fx_hash::HashSet::default();
    while visited.insert(scope) {
        let owner = source.classifier(scope)?;
        if !owner.sealed_subclasses.is_empty() {
            let candidate = type_name_nested_child(scope, name);
            if classifier_subtype(source, candidate, scope) {
                return Some(candidate);
            }
        }
        let Some(ClassifierDeclarationName::Nested { owner, .. }) = &owner.declaration_name else {
            break;
        };
        if !classifier_subtype(source, expected.obj_internal()?, *owner) {
            break;
        }
        scope = *owner;
    }
    None
}

fn classifier_subtype(source: &dyn SymbolSource, ty: TypeName, supertype: TypeName) -> bool {
    source.classifier(ty).is_some()
        && crate::assignable::is_subtype(
            &crate::assignable::TyCtx::new(),
            &crate::symbol_resolver::SourceOracle(source),
            Ty::obj_name(ty),
            Ty::obj_name(supertype),
        )
}

fn definite_contextual_type(
    source: &dyn SymbolSource,
    expected: Ty,
    has_extra_bounds: &impl Fn(Ty) -> bool,
    active: &mut crate::fx_hash::HashSet<crate::types::TyParamName>,
) -> Option<Ty> {
    use crate::types::TyKind;

    match expected.kind() {
        TyKind::Obj(..) => Some(expected),
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::DefinitelyNotNull(inner)
        | TyKind::OutProjection(inner) => {
            definite_contextual_type(source, inner, has_extra_bounds, active)
        }
        TyKind::TyParam(identity, bound) | TyKind::Var(identity, bound) => {
            if std::env::var_os("KRUSTY_TRACE_CONTEXTUAL_TYPES").is_some() {
                eprintln!(
                    "contextual formal {identity:?}, embedded {bound:?}, declared {:?}, extra: {}",
                    source.type_variable_bounds(identity.as_str()),
                    has_extra_bounds(expected)
                );
            }
            if has_extra_bounds(expected) || !active.insert(identity) {
                return None;
            }
            let declared = source.type_variable_bounds(identity.as_str());
            let selected = match declared.as_slice() {
                [] if !matches!(bound.kind(), TyKind::Intersection(_)) => Some(bound),
                [single] => Some(*single),
                _ => None,
            };
            let resolved = selected.and_then(|selected| {
                definite_contextual_type(source, selected, has_extra_bounds, active)
            });
            active.remove(&identity);
            resolved
        }
        TyKind::Intersection(parts) => {
            let ctx = crate::assignable::TyCtx::new();
            let oracle = crate::symbol_resolver::SourceOracle(source);
            parts.iter().copied().find_map(|part| {
                let root = definite_contextual_type(source, part, has_extra_bounds, active)?;
                if parts.iter().all(|other| {
                    part == *other || crate::assignable::is_subtype(&ctx, &oracle, part, *other)
                }) {
                    Some(root)
                } else {
                    None
                }
            })
        }
        _ => None,
    }
}
