//! A classifier's interface delegations as its primary constructor evaluates them.
//!
//! The finalized classifier header fixes which interfaces are delegated and which declarations the
//! generated forwarders override. Checking the constructor types each delegate value; the calls a
//! forwarder makes on that value are selected from its type here (see
//! [`super::interface_delegation::delegate_member_calls`]).

use super::*;

/// Whether the delegate expression `source` is resolved against the delegated interface, which is
/// then its type, as in kotlinc: `if`, `when`, `try`, `?:` and `!!`. Any other delegate keeps its
/// own type.
pub(crate) fn takes_delegated_interface_type(source: &Expr) -> bool {
    matches!(
        source,
        Expr::If { .. }
            | Expr::When { .. }
            | Expr::Try { .. }
            | Expr::Elvis { .. }
            | Expr::NotNull { .. }
    )
}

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
        let delegate = if takes_delegated_interface_type(self.file.expr(value)) {
            delegation.interface.get()
        } else {
            delegate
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
