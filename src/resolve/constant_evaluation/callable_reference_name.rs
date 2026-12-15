//! The Kotlin name (`KCallable.name`) of the declaration a callable reference selected.

use crate::ast::{Expr, ExprId, File, Stmt};
use crate::frontend::{NameReadReceiver, ReferenceNameRead};
use crate::fx_hash::HashMap;
use crate::types::{type_name, Ty};

use super::super::{
    CallableReferenceBinding, CallableReferenceTarget, ConstructorReferenceOuter, ExprLowering,
};

/// What a reference literal's `name` reads: the selected declaration's Kotlin name, and how its
/// receiver is bound.
pub(in crate::resolve) struct ReferenceName<'a> {
    pub(in crate::resolve) name: &'a str,
    pub(in crate::resolve) receiver: ReferenceReceiver,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::resolve) enum ReferenceReceiver {
    /// No value receiver: a top-level or local declaration, a classifier's callable, an unbound
    /// member, or a singleton receiver.
    None,
    /// A value receiver: the expression written before `::`, if the reference has one.
    Value,
    /// An implicit `this`.
    Implicit,
}

/// The name kotlinc gives the declaration `lowering` selected: a constructor is `<init>`, a
/// fun-interface constructor is the interface's own name, and `invoke` of a function value is
/// `invoke`. Every other declaration has its declared name.
pub(in crate::resolve) fn selected_reference_name<'a>(
    file: &'a File,
    lowering: &'a ExprLowering,
) -> Option<ReferenceName<'a>> {
    let (name, receiver) = match lowering {
        ExprLowering::LocalFunction {
            stmt_id,
            bound_receiver,
        }
        | ExprLowering::AdaptedLocalFunctionRef {
            stmt_id,
            bound_receiver,
            ..
        } => {
            let Stmt::LocalFun(function) = file.stmt(*stmt_id) else {
                return None;
            };
            (function.name.as_str(), explicit_when(*bound_receiver))
        }
        ExprLowering::SamConstructorReference { interface_name, .. } => {
            (interface_name.as_deref()?, ReferenceReceiver::None)
        }
        ExprLowering::ConstructorRef { outer, .. } => (
            "<init>",
            match outer {
                ConstructorReferenceOuter::Unbound => ReferenceReceiver::None,
                ConstructorReferenceOuter::Expression(_) => ReferenceReceiver::Value,
                ConstructorReferenceOuter::Implicit(_) => ReferenceReceiver::Implicit,
            },
        ),
        ExprLowering::TopLevelFunctionRef(reference) => {
            (reference.target.name.as_str(), ReferenceReceiver::None)
        }
        ExprLowering::AdaptedRef { target, .. } => (target.name.as_str(), ReferenceReceiver::None),
        ExprLowering::CallableReference { binding, target }
        | ExprLowering::AdaptedCallableReference {
            binding, target, ..
        } => (
            target_name(target),
            match binding {
                CallableReferenceBinding::Bound => ReferenceReceiver::Value,
                CallableReferenceBinding::ImplicitThis => ReferenceReceiver::Implicit,
                CallableReferenceBinding::Unbound | CallableReferenceBinding::Singleton(_) => {
                    ReferenceReceiver::None
                }
            },
        ),
        ExprLowering::FunctionInvokeReference { .. } => ("invoke", ReferenceReceiver::Value),
        _ => return None,
    };
    Some(ReferenceName { name, receiver })
}

/// A bound extension receiver is skipped by kotlinc's constant callable-reference evaluator.
pub(super) fn binds_extension_receiver(lowering: &ExprLowering) -> bool {
    match lowering {
        ExprLowering::LocalFunction { bound_receiver, .. }
        | ExprLowering::AdaptedLocalFunctionRef { bound_receiver, .. } => *bound_receiver,
        ExprLowering::CallableReference { target, .. }
        | ExprLowering::AdaptedCallableReference { target, .. } => match target {
            CallableReferenceTarget::Extension { .. } => true,
            CallableReferenceTarget::Property(property) => property.extension_facade.is_some(),
            _ => false,
        },
        _ => false,
    }
}

fn explicit_when(bound: bool) -> ReferenceReceiver {
    if bound {
        ReferenceReceiver::Value
    } else {
        ReferenceReceiver::None
    }
}

fn target_name(target: &CallableReferenceTarget) -> &str {
    match target {
        CallableReferenceTarget::Classifier(member)
        | CallableReferenceTarget::Member { member, .. } => &member.name,
        CallableReferenceTarget::ClassifierProperty { name, .. } => name,
        CallableReferenceTarget::Extension { callable, .. } => &callable.name,
        CallableReferenceTarget::Property(property) => &property.name,
        CallableReferenceTarget::TopLevelProperty(property) => &property.name,
    }
}

/// The `KCallable.name` reads whose receiver is a reference literal (`A::p.name`, `a::p.name`,
/// `Object::p.name`), each with the name it reads. kotlinc replaces such a read by the selected
/// declaration's name, so the reference is never created and its class is never written or
/// numbered; a value the reference binds is still evaluated, and discarded.
///
/// A reference bound to an implicit receiver keeps its read: kotlinc drops that receiver without
/// capturing it, while capture accounting has already recorded its use.
pub(in crate::resolve) fn reference_name_reads(
    file: &File,
    fragment: super::super::SourceFragmentMode,
    expr_lowers: &HashMap<ExprId, ExprLowering>,
) -> crate::frontend::ReferenceNameReads {
    // `kotlin.reflect.KCallable.name: String`, the member property every callable reference's
    // `name` selects, whatever reference type it is read through.
    let callable_name = type_name("kotlin/reflect/KCallable");
    let selects_name = |expression: &ExprId| {
        matches!(
            expr_lowers.get(expression),
            Some(ExprLowering::MemberPropertyRead { name, owner, declaration_ty, .. })
                if *owner == callable_name && name == "name" && *declaration_ty == Ty::String
        )
    };
    let reads = expr_lowers
        .keys()
        .copied()
        .filter(selects_name)
        .filter_map(|read| {
            let Expr::Member { receiver, .. } = file.expr(read) else {
                return None;
            };
            if file.class_literal_references.contains(&receiver.0) {
                return None;
            }
            let Expr::CallableRef {
                receiver: written_receiver,
                ..
            } = file.expr(*receiver)
            else {
                return None;
            };
            let lowering = expr_lowers.get(receiver)?;
            let singleton = match lowering {
                ExprLowering::CallableReference {
                    binding: CallableReferenceBinding::Singleton(singleton),
                    ..
                }
                | ExprLowering::AdaptedCallableReference {
                    binding: CallableReferenceBinding::Singleton(singleton),
                    ..
                } => Some(NameReadReceiver::Singleton(singleton.classifier)),
                _ => None,
            };
            let selected = selected_reference_name(file, lowering)?;
            // A value receiver that is not written (`::topLevel`) binds nothing.
            let bound = match selected.receiver {
                ReferenceReceiver::None => singleton,
                ReferenceReceiver::Value => (*written_receiver).map(NameReadReceiver::Expression),
                ReferenceReceiver::Implicit => return None,
            };
            let replacement = ReferenceNameRead {
                name: Box::from(selected.name),
                receiver: bound,
            };
            Some((read, (*receiver, replacement)))
        })
        .collect();
    crate::frontend::ReferenceNameReads {
        reads,
        released_syntax: fragment != super::super::SourceFragmentMode::Complete,
    }
}
