//! The function type kinds the hosted plugins register: a function type written with a kind's
//! annotation is a type of that kind, unrelated to other function types.

use std::sync::Arc;

use crate::types::{FnAnnotationSite, Ty, TyKind, TypeName};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FunctionTypeKind {
    /// The annotation that makes a function type one of this kind.
    pub(crate) annotation: TypeName,
    /// The kind's classifiers without their arity: `FooFunction` of `FooFunction0`.
    pub(crate) classifier_prefix: TypeName,
}

/// One compilation's kinds, in the order the plugins registered them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FunctionTypeKinds(Arc<[FunctionTypeKind]>);

impl FunctionTypeKinds {
    pub(crate) fn new(kinds: Vec<FunctionTypeKind>) -> Self {
        Self(kinds.into())
    }

    /// `ty`, of the kind its own type-use annotation names. Any other type unchanged.
    pub(crate) fn apply(&self, ty: Ty) -> Ty {
        let TyKind::Fun(signature) = ty.kind() else {
            return ty;
        };
        signature
            .annotations
            .iter()
            .filter(|written| written.site == FnAnnotationSite::Type)
            .find_map(|written| {
                self.0
                    .iter()
                    .find(|kind| kind.annotation == written.annotation)
            })
            .map_or(ty, |kind| {
                ty.with_function_kind(Some(kind.classifier_prefix))
            })
    }
}
