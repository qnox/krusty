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
            let selected = calls
                .values_mut()
                .chain(operators.values_mut())
                .chain(statements.values_mut());
            for call in selected {
                if let ResolvedCall::Member(selected) = call {
                    let actual = selected.member.stable_declaration.and_then(|declaration| {
                        self.resolved_index?
                            .source_fragments()
                            .actualized_alias_function(declaration)
                    });
                    if std::env::var_os("KRUSTY_DIAG_ACTUALIZED_OPERATORS").is_some()
                        && selected.member.name == "compareTo"
                    {
                        eprintln!(
                            "compare member receiver={:?} owner={:?} source={:?} actual={actual:?}",
                            selected.receiver,
                            selected.member.owner,
                            selected.member.stable_declaration
                        );
                    }
                    if let Some(actual) = actual {
                        if let Some(declaration) = self.libraries.external_callable(actual.external)
                        {
                            let mut implementation = ResolvedMember::from_callable(
                                actual.receiver,
                                declaration.callable,
                                selected.projected_return_hazard,
                            );
                            implementation.declaring_receiver =
                                declaring_receiver(&source, &implementation);
                            implementation.actualized_expect_member = true;
                            implementation.ret = selected.ret;
                            implementation.member.params =
                                std::mem::take(&mut selected.member.params);
                            implementation.member.call_sig = selected.member.call_sig.clone();
                            *selected = implementation;
                            continue;
                        }
                    }
                    selected.declaring_receiver = declaring_receiver(&source, selected);
                }
            }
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
    let owner = selected.member.owner?;
    let receiver = selected.receiver.non_null();
    if receiver.kotlin_class_internal()? == owner
        || source.classifier(owner)?.type_params.is_empty()
    {
        return None;
    }
    crate::symbol_resolver::applied_hierarchy(source, receiver)
        .into_iter()
        .find_map(|(classifier, applied, _)| (classifier == owner).then_some(applied))
}
