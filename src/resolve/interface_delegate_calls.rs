//! A classifier's interface delegations as its primary constructor evaluates them.
//!
//! The finalized classifier header fixes which interfaces are delegated and which declarations the
//! generated forwarders override. Checking the constructor types each delegate value; the calls a
//! forwarder makes on that value are selected from its type here (see
//! [`super::interface_delegation::delegate_member_calls`]).

use super::*;
use crate::fir::{DeclarationId, ExternalCallableId, ResolvedDelegateMemberCalls};

/// What checking a classifier's constructor recorded of one delegate value.
#[derive(Clone, Debug)]
pub enum CheckedInterfaceDelegate {
    /// The calls the delegation's forwarders make on the value.
    Selected(Box<[ResolvedDelegateMemberCalls]>),
    /// The value's class is local to the checked body, or extends one that is. The members of
    /// such a class have no published signature until the whole body is checked, so its calls are
    /// selected after that ([`complete_local_delegates`]).
    AwaitsLocalSignatures {
        classifier: DeclarationId,
        delegation: usize,
        delegate: Ty,
    },
}

impl CheckedInterfaceDelegate {
    pub fn selected(&self) -> Option<&[ResolvedDelegateMemberCalls]> {
        match self {
            Self::Selected(calls) => Some(calls),
            Self::AwaitsLocalSignatures { .. } => None,
        }
    }
}

/// Select the forwarder calls on every delegate value of `info` whose class is body-local, once
/// the signatures the checked bodies gave that class are published in `index`. A value whose class
/// the caller did not publish keeps waiting; the constructor that needs its calls is not built.
pub(crate) fn complete_local_delegates(
    info: &mut TypeInfo,
    index: &crate::fir::ResolvedModuleIndex,
    libraries: &dyn SymbolSource,
    source_file: u32,
) -> Result<(), ExternalCallableId> {
    let mut awaiting = info
        .interface_delegate_calls
        .iter()
        .filter_map(|(&value, checked)| match *checked {
            CheckedInterfaceDelegate::Selected(_) => None,
            CheckedInterfaceDelegate::AwaitsLocalSignatures {
                classifier,
                delegation,
                delegate,
            } => Some((value, classifier, delegation, delegate)),
        })
        .collect::<Vec<_>>();
    awaiting.sort_unstable_by_key(|&(value, ..)| value.0);
    for (value, classifier, ordinal, delegate) in awaiting {
        let Some(delegation) = index
            .classifier_header(classifier)
            .and_then(|header| header.interface_delegations.get(ordinal))
        else {
            continue;
        };
        let module = crate::fir::StreamedModuleSymbols::for_file(
            index,
            delegation.actual_surface_source.unwrap_or(source_file),
        );
        let source = crate::symbol_source::CompositeSource::new(vec![&module, libraries]);
        let Some(calls) = super::interface_delegation::delegate_member_calls(
            &source, index, delegation, delegate,
        ) else {
            continue;
        };
        let calls = CheckedInterfaceDelegate::Selected(calls);
        builtin_implementation::record_selection(
            &mut info.builtin_implementations,
            libraries,
            &calls,
        )?;
        info.interface_delegate_calls.insert(value, calls);
    }
    Ok(())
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

    /// The declaration of classifier `d`, whose finalized header carries its delegations.
    fn delegating_declaration(&self, d: DeclId) -> Option<DeclarationId> {
        let (active, index) = self.active_declarations.zip(self.resolved_index)?;
        active.canonical_classifier_declaration(d, index)
    }

    /// Whether members of `delegate` may be declared by a class local to a function body.
    fn has_body_local_members(
        &self,
        index: &crate::fir::ResolvedModuleIndex,
        mut delegate: Ty,
    ) -> bool {
        while let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = delegate.non_null().kind() {
            delegate = bound;
        }
        let Some(declaration) = delegate
            .non_null()
            .obj_internal()
            .and_then(|classifier| index.classifier_declaration(classifier))
        else {
            return false;
        };
        let local = |declaration: DeclarationId| {
            index
                .declaration_header(declaration)
                .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS))
        };
        local(declaration)
            || index
                .superclass_chain(declaration)
                .into_iter()
                .flatten()
                .any(|&class| index.classifier_declaration(class).is_some_and(local))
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
        let Some(classifier) = self.delegating_declaration(d) else {
            return;
        };
        let Some(delegation) = self
            .finalized_interface_delegations(d)
            .and_then(|delegations| delegations.get(ordinal))
        else {
            return;
        };
        if self.has_body_local_members(index, delegate) {
            self.interface_delegate_calls.insert(
                value,
                CheckedInterfaceDelegate::AwaitsLocalSignatures {
                    classifier,
                    delegation: ordinal,
                    delegate,
                },
            );
            return;
        }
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
                self.interface_delegate_calls
                    .insert(value, CheckedInterfaceDelegate::Selected(calls));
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
