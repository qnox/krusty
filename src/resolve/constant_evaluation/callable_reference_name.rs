//! The Kotlin name (`KCallable.name`) of the declaration a callable reference selected.

use crate::ast::{Expr, ExprId, File, Stmt};
use crate::fx_hash::HashMap;
use crate::types::SemanticCallRole;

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

/// The `KCallable.name` reads whose receiver is a reference literal that binds no value
/// (`A::p.name`, `::f.name`), each with the name it reads. kotlinc replaces such a read by the
/// selected declaration's name, so the reference is never created and its class is never written
/// or numbered. A reference bound to a value, including a singleton object, keeps its read.
pub(in crate::resolve) fn reference_name_reads(
    file: &File,
    fragment: super::super::SourceFragmentMode,
    expr_lowers: &HashMap<ExprId, ExprLowering>,
    resolved_calls: &HashMap<ExprId, super::super::ResolvedCall>,
) -> crate::frontend::ReferenceNameReads {
    let selects_name = |expression: &ExprId| {
        let role = match expr_lowers.get(expression) {
            Some(ExprLowering::MemberPropertyRead {
                accessor: Some(accessor),
                ..
            }) => accessor.semantic_role,
            _ => match resolved_calls.get(expression) {
                Some(super::super::ResolvedCall::Member(member)) => member.member.semantic_role,
                _ => None,
            },
        };
        role == Some(SemanticCallRole::KotlinCallableReferenceName)
    };
    let reads = expr_lowers
        .keys()
        .chain(resolved_calls.keys())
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
            let singleton = matches!(
                lowering,
                ExprLowering::CallableReference {
                    binding: CallableReferenceBinding::Singleton(_),
                    ..
                } | ExprLowering::AdaptedCallableReference {
                    binding: CallableReferenceBinding::Singleton(_),
                    ..
                }
            );
            let selected = selected_reference_name(file, lowering)?;
            // A value receiver that is not written (`::topLevel`) binds nothing.
            let binds_nothing = match selected.receiver {
                ReferenceReceiver::None => true,
                ReferenceReceiver::Value => written_receiver.is_none(),
                ReferenceReceiver::Implicit => false,
            };
            (binds_nothing && !singleton).then(|| (read, (*receiver, Box::from(selected.name))))
        })
        .collect();
    crate::frontend::ReferenceNameReads {
        reads,
        released_syntax: fragment != super::super::SourceFragmentMode::Complete,
    }
}
