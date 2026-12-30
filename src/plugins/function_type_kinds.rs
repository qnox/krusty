//! The function type kinds the hosted plugins register: a function type written with a kind's
//! annotation is a type of that kind, unrelated to other function types.

use std::sync::Arc;

use crate::types::{Ty, TyKind, TypeName};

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
        match self.named_by(signature.type_annotations()) {
            Some(kind) => ty.with_function_kind(Some(kind)),
            None => ty,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The annotation of the kind `ty` took although it is also `suspend`, which asks one
    /// function type to be of two kinds.
    pub(crate) fn suspend_conflict(&self, ty: Ty) -> Option<TypeName> {
        let TyKind::Fun(signature) = ty.non_null().kind() else {
            return None;
        };
        let prefix = signature.kind.filter(|_| signature.suspend)?;
        self.0
            .iter()
            .find(|kind| kind.classifier_prefix == prefix)
            .map(|kind| kind.annotation)
    }

    /// The kind that the first of `annotations` naming one names.
    pub(crate) fn named_by(
        &self,
        mut annotations: impl Iterator<Item = TypeName>,
    ) -> Option<TypeName> {
        annotations.find_map(|annotation| {
            self.0
                .iter()
                .find(|kind| kind.annotation == annotation)
                .map(|kind| kind.classifier_prefix)
        })
    }
}
