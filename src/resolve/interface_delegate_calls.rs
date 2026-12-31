//! A classifier's interface delegations as its primary constructor evaluates them.
//!
//! The finalized classifier header fixes which interfaces are delegated and which declarations the
//! generated forwarders override. Checking the constructor types each delegate value; the calls a
//! forwarder makes on that value are selected from its type here (see
//! [`super::interface_delegation::delegate_member_calls`]).

use super::*;

impl Checker<'_> {
    /// The delegated interface of each `by` clause of `cl`, from its finalized header.
    pub(super) fn finalized_delegation_interfaces(
        &mut self,
        d: DeclId,
        current_owner: Option<TypeName>,
        cl: &ClassDecl,
    ) -> Vec<Ty> {
        let interfaces = if self.active_declarations.is_some() {
            self.finalized_interface_delegations(d).map(|delegations| {
                delegations
                    .iter()
                    .map(|delegation| delegation.interface.get())
                    .collect::<Vec<_>>()
            })
        } else {
            current_owner
                .and_then(|owner| {
                    self.module
                        .legacy_symbols()
                        .and_then(|symbols| symbols.class_by_type_name(owner))
                })
                .map(|class| class.delegated_interfaces.clone())
        };
        match interfaces {
            Some(interfaces) if interfaces.len() == cl.interface_delegations.len() => interfaces,
            // Only diagnostic recovery checks a classifier whose header did not finalize every
            // delegation (or did not finalize at all): an unresolved supertype was already
            // reported, and that error explains the module. Anywhere else the header is complete.
            _ if self.diags.has_errors() => Vec::new(),
            Some(interfaces) => {
                self.diags.internal_error(
                    cl.span,
                    format!(
                        "internal error: finalized interface-delegation count {} does not match source count {}",
                        interfaces.len(),
                        cl.interface_delegations.len(),
                    ),
                );
                Vec::new()
            }
            None => {
                self.diags.internal_error(
                    cl.span,
                    "internal error: interface delegation has no finalized classifier header",
                );
                Vec::new()
            }
        }
    }

    /// Type the delegate value of each `by` clause of `cl` against its finalized interface, and
    /// select the calls the forwarders make on it.
    pub(super) fn check_interface_delegation_values(
        &mut self,
        d: DeclId,
        current_owner: Option<TypeName>,
        cl: &ClassDecl,
        scope: &CheckerScope<'_>,
        is_anonymous_object: bool,
    ) {
        let finalized_delegation_interfaces =
            self.finalized_delegation_interfaces(d, current_owner, cl);
        for (delegation_index, delegation) in cl.interface_delegations.iter().enumerate() {
            let expected = finalized_delegation_interfaces
                .get(delegation_index)
                .copied();
            // The forwarders call the delegate at its own type, which is the type of the field
            // that holds it: a function type that the expected view derives from a class stays that
            // class for member selection.
            let (actual, delegate) = match expected {
                Some(expected) => {
                    let nominal = self.expr_expected(scope, delegation.value, expected);
                    let actual = self.recorded_expression_type_for_expected(
                        scope,
                        delegation.value,
                        nominal,
                        expected,
                    );
                    let own_type = actual.non_null().is_fun()
                        && !nominal.non_null().is_fun()
                        && self.receiver_is_assignable(nominal, expected);
                    (actual, if own_type { nominal } else { actual })
                }
                None => {
                    let actual = self.expr(scope, delegation.value);
                    (actual, actual)
                }
            };
            if let Some(expected) = expected {
                self.expect_assignable(
                    expected,
                    actual,
                    self.span(delegation.value),
                    "interface delegation",
                );
                self.record_delegate_calls(d, delegation_index, delegation.value, delegate);
            }
            if !is_anonymous_object {
                self.finish_executable_root(delegation.value);
            }
        }
    }

    fn finalized_interface_delegations(
        &self,
        d: DeclId,
    ) -> Option<&[crate::fir::ResolvedInterfaceDelegation]> {
        let (active, index) = self.active_declarations.zip(self.resolved_index)?;
        let declaration = active.canonical_classifier_declaration(d, index)?;
        Some(&index.classifier_header(declaration)?.interface_delegations)
    }

    /// Select the calls the forwarders of delegation `ordinal` make on its checked delegate value.
    /// Only a finalized header carries forwarders; a classifier still being declared has none.
    pub(super) fn record_delegate_calls(
        &mut self,
        d: DeclId,
        ordinal: usize,
        value: ExprId,
        delegate: Ty,
    ) {
        let Some(index) = self.resolved_index else {
            return;
        };
        let Some(delegation) = self
            .finalized_interface_delegations(d)
            .and_then(|delegations| delegations.get(ordinal))
        else {
            return;
        };
        let normal = self.fed_source();
        let actual = delegation
            .actual_surface_source
            .map(|file| crate::fir::StreamedModuleSymbols::for_file(index, file));
        let actual_symbols = actual
            .as_ref()
            .map(|actual| crate::symbol_source::CompositeSource::new(vec![actual, self.libraries]));
        let source = actual_symbols
            .as_ref()
            .map_or(&normal as &dyn SymbolSource, |actual| actual);
        let calls =
            super::interface_delegation::delegate_member_calls(source, index, delegation, delegate);
        match calls {
            Some(calls) => {
                self.interface_delegate_calls.insert(value, calls);
            }
            // A delegate that is not the interface was already reported where its value was
            // checked against the interface; anywhere else every forwarded member is implemented.
            None if self.diags.has_errors() => {}
            None => self.diags.internal_error(
                self.span(value),
                "internal error: the delegate does not implement a forwarded interface member",
            ),
        }
    }
}
