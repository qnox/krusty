//! Provider-backed planning facts for checked runtime type operations.
//!
//! This module reduces both sides of an `is` or `as` operation to the declaration-published
//! classifier role that Kotlin compares after erasure. The resolver plans a source operation with
//! it and library body lowering plans the same decision for a KLIB body's, from one rule.

use std::collections::HashSet;

use crate::symbol_source::SymbolSource;
use crate::types::{ClassifierRole, Ty, TyKind, TypeName};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ErasedBound {
    Classifier(Ty),
    Function(ClassifierRole),
}

pub(crate) fn same_erased_upper_bound(source: &dyn SymbolSource, operand: Ty, target: Ty) -> bool {
    same_erased_bounds(operand, target, |name| {
        source.classifier(name).and_then(|ty| ty.classifier_role())
    })
}

/// Compare already resolved types at the checked FIR boundary. Kotlin's builtin callable
/// classifiers are sufficient to normalize the nominal and structural forms of a function type.
pub(crate) fn same_checked_type_erasure(operand: Ty, target: Ty) -> bool {
    same_erased_bounds(operand, target, |name| {
        let classifier = crate::libraries::function_classifiers::classifier(name)?;
        if classifier.is_reflective() {
            return None;
        }
        function_role(classifier.arity(), classifier.is_suspend())
    })
}

fn function_role(arity: usize, suspend: bool) -> Option<ClassifierRole> {
    let arity = u8::try_from(arity).ok()?;
    Some(if suspend {
        ClassifierRole::SuspendFunctionOfArity(arity)
    } else {
        ClassifierRole::FunctionOfArity(arity)
    })
}

fn same_erased_bounds(
    operand: Ty,
    target: Ty,
    classify: impl Fn(TypeName) -> Option<ClassifierRole>,
) -> bool {
    erased_bound(&classify, operand)
        .is_some_and(|operand| Some(operand) == erased_bound(&classify, target))
}

fn erased_bound(
    classify: &impl Fn(TypeName) -> Option<ClassifierRole>,
    ty: Ty,
) -> Option<ErasedBound> {
    let mut current = ty.non_null();
    let mut seen = HashSet::new();
    loop {
        match current.kind() {
            TyKind::TyParam(name, bound) | TyKind::Var(name, bound) if seen.insert(name) => {
                current = bound.non_null()
            }
            TyKind::DefinitelyNotNull(inner) => current = inner.non_null(),
            TyKind::Obj(name, _) => {
                let role = classify(name);
                return Some(match role {
                    Some(
                        role @ (ClassifierRole::FunctionOfArity(_)
                        | ClassifierRole::SuspendFunctionOfArity(_)),
                    ) => ErasedBound::Function(role),
                    Some(
                        ClassifierRole::MappedCollection(_) | ClassifierRole::ExternalInterface,
                    )
                    | None => ErasedBound::Classifier(Ty::obj_name(name).canonical_semantic()),
                });
            }
            TyKind::Fun(signature) => {
                return function_role(signature.params.len(), signature.suspend)
                    .map(ErasedBound::Function);
            }
            TyKind::TyParam(..)
            | TyKind::Var(..)
            | TyKind::Nullable(_)
            | TyKind::PlatformNullable(_)
            | TyKind::Null
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::InProjection(_)
            | TyKind::OutProjection(_)
            | TyKind::StarProjection(_)
            | TyKind::Intersection(_) => return None,
            _ => return Some(ErasedBound::Classifier(current)),
        }
    }
}
