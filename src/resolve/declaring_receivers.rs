//! The declaring-class application of each selected member's dispatch receiver.
//!
//! A member declared on a generic class reads the class's type parameters. When the call's
//! receiver names a subclass (`Derived : Base<String>`), the receiver's own type arguments do
//! not bind them; its applied supertype does. The checker publishes that application on the
//! selected member once the selection is final, so lowering binds the parameters from a checked
//! fact rather than walking a hierarchy.

use super::{Checker, ResolvedCall};
use crate::symbol_resolver::ResolvedMember;
use crate::types::Ty;

impl Checker<'_> {
    /// Record on every selected member call whose receiver is a proper subclass of a generic
    /// declaring class the receiver applied as that class.
    pub(super) fn publish_member_declaring_receivers(&mut self) {
        let mut calls = std::mem::take(&mut self.resolved_calls);
        let mut operators = std::mem::take(&mut self.resolved_operator_calls);
        let mut statements = std::mem::take(&mut self.resolved_stmt_operator_calls);
        {
            let source = self.fed_source();
            let publish = |call: &mut ResolvedCall| {
                let ResolvedCall::Member(selected) = call else {
                    return None;
                };
                let actual = selected.member.stable_declaration.and_then(|declaration| {
                    self.resolved_index?
                        .source_fragments()
                        .actualized_alias_callable(declaration)
                });
                if let Some(declaration) = actual.and_then(|actual| {
                    self.libraries
                        .external_callable(actual.external)
                        .map(|declaration| (actual.receiver, declaration.callable))
                }) {
                    let (receiver, callable) = declaration;
                    let mut implementation = ResolvedMember::from_callable(
                        receiver,
                        callable,
                        selected.projected_return_hazard,
                    );
                    implementation.declaring_receiver =
                        declaring_receiver(&source, &implementation);
                    implementation.actualized_expect_member = true;
                    implementation.ret = selected.ret;
                    implementation.member.params = std::mem::take(&mut selected.member.params);
                    implementation.member.call_sig = selected.member.call_sig.clone();
                    implementation.context_args = std::mem::take(&mut selected.context_args);
                    return Some(ResolvedCall::Member(implementation));
                }
                selected.declaring_receiver = declaring_receiver(&source, selected);
                None
            };
            calls.replace_selections(publish);
            let mut replace_operator = |target: &mut super::ResolvedOperatorCall| {
                publish(target.call.as_mut()).map(|replacement| super::ResolvedOperatorCall {
                    call: Box::new(replacement),
                    generic: target.generic.take(),
                    arguments: target.arguments.take(),
                })
            };
            operators.replace_selections(&mut replace_operator);
            statements.replace_selections(&mut replace_operator);
        }
        self.resolved_calls = calls;
        self.resolved_operator_calls = operators;
        self.resolved_stmt_operator_calls = statements;
    }
}

/// `selected.receiver` applied as the member's declaring class when that class is generic and
/// the receiver names one of its proper subclasses.
fn declaring_receiver(
    source: &dyn crate::symbol_source::SymbolSource,
    selected: &ResolvedMember,
) -> Option<Ty> {
    applied_declaring_class(source, selected.member.owner?, selected.receiver)
}

/// `receiver` applied as `owner` when `owner` is generic and `receiver` names one of its proper
/// subclasses: the application that binds the declaring class's type parameters.
pub(super) fn applied_declaring_class(
    source: &dyn crate::symbol_source::SymbolSource,
    owner: crate::types::TypeName,
    receiver: Ty,
) -> Option<Ty> {
    let receiver = receiver.non_null();
    if receiver.kotlin_class_internal()? == owner
        || source.classifier(owner)?.type_params.is_empty()
    {
        return None;
    }
    crate::symbol_resolver::applied_hierarchy(source, receiver)
        .into_iter()
        .find_map(|(classifier, applied, _)| (classifier == owner).then_some(applied))
}
