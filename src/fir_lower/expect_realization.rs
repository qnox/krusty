//! Realization of the `expect` declarations a common source binds.
//!
//! In a refined fragment hierarchy a common source binds a top-level `expect` function or property
//! by its own declaration and signature, as kotlinc does. The same applies to the constructor of
//! an expected classifier actualized by a source class alias. Every target realizes the `actual` that
//! replaces it, so a selection of the `expect` is lowered as that `actual`: the published
//! actualization pair decides it, never a lookup.

use std::borrow::Cow;

use crate::fir::{CallableId, FirPropertyReferenceTarget, PropertyId, ResolvedModuleIndex};

/// The callable a selection of `callable` is realized as: the `actual` replacing it when
/// `callable` is an `expect` a common source bound, otherwise `callable` itself.
pub(super) fn realized_callable(index: &ResolvedModuleIndex, callable: CallableId) -> CallableId {
    index
        .callable(callable)
        .and_then(|header| {
            index
                .source_fragments()
                .replacing_actual(header.declaration)
        })
        .and_then(|actual| index.callable_for_declaration(actual))
        .map_or(callable, |actual| actual.id)
}

/// The property a selection of `property` is realized as: the `actual` replacing it when
/// `property` is an `expect` a common source bound, otherwise `property` itself.
pub(super) fn realized_property(index: &ResolvedModuleIndex, property: PropertyId) -> PropertyId {
    index
        .property(property)
        .and_then(|header| {
            index
                .source_fragments()
                .replacing_actual(header.declaration)
        })
        .and_then(|actual| index.property_for_declaration(actual))
        .unwrap_or(property)
}

/// A property reference realizes the same getter and setter declaration as a read or a write.
pub(super) fn realized_property_reference<'a>(
    index: &ResolvedModuleIndex,
    target: &'a FirPropertyReferenceTarget,
) -> Cow<'a, FirPropertyReferenceTarget> {
    use FirPropertyReferenceTarget::{Module, SpecializedModule};

    let (Module(property) | SpecializedModule { property, .. }) = target else {
        return Cow::Borrowed(target);
    };
    let actual = realized_property(index, *property);
    if actual == *property {
        return Cow::Borrowed(target);
    }
    let mut realized = target.clone();
    if let Module(property) | SpecializedModule { property, .. } = &mut realized {
        *property = actual;
    }
    Cow::Owned(realized)
}

/// Realize a checked constructor target through the implementation the header matcher selected.
pub(super) fn realized_constructor<'a>(
    index: &ResolvedModuleIndex,
    target: &'a crate::fir::FirConstructorTarget,
    parameters: &[crate::fir::ResolvedTy],
) -> Cow<'a, crate::fir::FirConstructorTarget> {
    use crate::fir::FirConstructorTarget;

    let FirConstructorTarget::Module {
        declaration,
        annotation,
    } = target
    else {
        return Cow::Borrowed(target);
    };
    if let Some(crate::source::ActualizedAliasMember::Constructor {
        external,
        classifier,
        declared_parameters,
    }) = index.callable(*declaration).and_then(|callable| {
        index
            .source_fragments()
            .actualized_alias_member(callable.declaration)
    }) {
        return Cow::Owned(FirConstructorTarget::External {
            declaration: *external,
            classifier: *classifier,
            parameters: parameters.into(),
            declared_parameters: declared_parameters.clone(),
            annotation: annotation.clone(),
        });
    }
    let actual = realized_callable(index, *declaration);
    if actual == *declaration {
        Cow::Borrowed(target)
    } else {
        Cow::Owned(FirConstructorTarget::Module {
            declaration: actual,
            annotation: annotation.clone(),
        })
    }
}
