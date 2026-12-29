//! Post-selection refinement of delegated-property `provideDelegate`/`getValue` targets from the
//! property's expected type and receiver substitutions.

use super::DelegateGetValueTarget;
use crate::libraries::GenericSig;
use crate::symbol_resolver::GSigBinds;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyParamName};

/// The declared bound of `ty`, when `ty` is one of the delegate call's own formals.
pub(super) fn open_formal_bound(signature: &GenericSig, ty: Ty) -> Option<Ty> {
    let name = ty.ty_param_name()?;
    let index = signature
        .formals
        .iter()
        .position(|formal| *formal == name)?;
    signature.formal_bounds.get(index)?.first().copied()
}

impl DelegateGetValueTarget {
    pub(super) fn unbound_own_type_parameters(&self) -> Vec<TyParamName> {
        let (formals, bindings) = match self {
            Self::Member {
                generic_sig,
                bindings,
                ..
            } => (
                generic_sig
                    .as_deref()
                    .map(|signature| signature.formals.as_slice()),
                bindings,
            ),
            Self::Extension {
                callable, bindings, ..
            } => (
                callable
                    .generic_sig
                    .as_deref()
                    .map(|signature| signature.formals.as_slice()),
                bindings,
            ),
            Self::MemberExtension { .. } => return Vec::new(),
        };
        formals
            .unwrap_or(&[])
            .iter()
            .copied()
            .filter(|formal| !bindings.contains_key(formal))
            .collect()
    }

    pub(super) fn generic_sig(&self) -> Option<&crate::libraries::GenericSig> {
        match self {
            Self::Member { generic_sig, .. } => generic_sig.as_deref(),
            Self::Extension { callable, .. } => callable.generic_sig.as_deref(),
            Self::MemberExtension { .. } => None,
        }
    }

    fn unbound_probe_signature(
        &self,
        unbound: &[TyParamName],
        ret: Ty,
    ) -> crate::libraries::GenericSig {
        let (formals, formal_bounds): (Vec<_>, Vec<_>) = self
            .generic_sig()
            .map(|generic| {
                generic
                    .formals
                    .iter()
                    .zip(&generic.formal_bounds)
                    .filter(|(formal, _)| unbound.contains(formal))
                    .map(|(&formal, bounds)| (formal, bounds.clone()))
                    .unzip()
            })
            .unwrap_or_default();
        crate::libraries::GenericSig {
            formals,
            formal_bounds,
            receiver: None,
            params: Vec::new(),
            ret,
            return_policy: Default::default(),
        }
    }

    pub(super) fn infer_unbound_against_expected(
        &self,
        source: &dyn SymbolSource,
        unbound: &[TyParamName],
        ret: Ty,
        expected: Ty,
    ) -> GSigBinds {
        let probe_sig = self.unbound_probe_signature(unbound, ret);
        let mut inferred = crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
            source,
            &probe_sig,
            expected,
            |actual, bound| crate::symbol_resolver::resolution_subtype(source, actual, bound),
        )
        .unwrap_or_default();
        inferred.retain(|name, _| unbound.contains(name));
        inferred
    }

    pub(super) fn resolved_unbound_bindings(
        &self,
        source: &dyn SymbolSource,
        unbound: &[TyParamName],
        inferred: &GSigBinds,
    ) -> GSigBinds {
        let mut resolved = inferred.clone();
        let Some(generic) = self.generic_sig() else {
            return resolved;
        };
        for formal in unbound {
            if resolved.contains_key(formal) {
                continue;
            }
            let bound = generic
                .formals
                .iter()
                .zip(&generic.formal_bounds)
                .find_map(|(candidate, bounds)| (candidate == formal).then_some(bounds))
                .and_then(|bounds| bounds.first().copied())
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            let resolved_ty = crate::symbol_resolver::specialize_final_signature_output_type(
                source,
                Ty::ty_param(formal.as_str(), bound),
                &resolved,
            );
            resolved.insert(*formal, resolved_ty);
        }
        resolved
    }

    pub(super) fn apply_inferred_bindings(
        &mut self,
        source: &dyn SymbolSource,
        inferred: &GSigBinds,
    ) {
        if inferred.is_empty() {
            return;
        }
        match self {
            Self::Member {
                bindings,
                generic_sig,
                params,
                ret,
                ..
            } => {
                for (&formal, &ty) in inferred {
                    bindings.insert(formal, ty);
                }
                for param in params {
                    *param = crate::symbol_resolver::specialize_signature_input_type(
                        source, *param, inferred,
                    );
                }
                if let Some(generic) = generic_sig.as_deref() {
                    *ret = crate::symbol_resolver::specialize_final_signature_output_type(
                        source,
                        generic.ret,
                        bindings,
                    );
                }
            }
            Self::Extension {
                callable, bindings, ..
            } => {
                for (&formal, &ty) in inferred {
                    bindings.insert(formal, ty);
                }
                for param in callable.params.iter_mut().skip(1) {
                    *param = crate::symbol_resolver::specialize_signature_input_type(
                        source, *param, inferred,
                    );
                }
                if let Some(generic) = callable.generic_sig.as_deref() {
                    callable.ret = crate::symbol_resolver::specialize_final_signature_output_type(
                        source,
                        generic.ret,
                        bindings,
                    );
                }
            }
            // `MemberExtension` carries neither own `generic_sig` nor own `bindings` (its
            // `unbound_own_type_parameters()` is always empty), while receiver-type refinement from
            // `provideDelegate` flows through `substitute_receiver_bindings` below.
            Self::MemberExtension { .. } => {
                unreachable!(
                    "member-extension delegate targets have no unbound own type parameters"
                )
            }
        }
    }

    pub(super) fn substitute_receiver_bindings(
        &mut self,
        source: &dyn SymbolSource,
        substitutions: &GSigBinds,
    ) {
        if substitutions.is_empty() {
            return;
        }
        match self {
            Self::Member {
                applied_receiver,
                params,
                ret,
                bindings,
                ..
            } => {
                *applied_receiver = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    *applied_receiver,
                    substitutions,
                );
                for param in params {
                    *param = crate::symbol_resolver::specialize_signature_input_type(
                        source,
                        *param,
                        substitutions,
                    );
                }
                *ret = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    *ret,
                    substitutions,
                );
                for bound in bindings.values_mut() {
                    *bound = crate::symbol_resolver::specialize_signature_output_type(
                        source,
                        *bound,
                        substitutions,
                    );
                }
            }
            Self::Extension {
                callable,
                applied_receiver,
                bindings,
                ..
            } => {
                *applied_receiver = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    *applied_receiver,
                    substitutions,
                );
                for param in callable.params.iter_mut().skip(1) {
                    *param = crate::symbol_resolver::specialize_signature_input_type(
                        source,
                        *param,
                        substitutions,
                    );
                }
                callable.ret = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    callable.ret,
                    substitutions,
                );
                for bound in bindings.values_mut() {
                    *bound = crate::symbol_resolver::specialize_signature_output_type(
                        source,
                        *bound,
                        substitutions,
                    );
                }
            }
            Self::MemberExtension {
                extension_receiver,
                params,
                ret,
                ..
            } => {
                *extension_receiver = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    *extension_receiver,
                    substitutions,
                );
                for param in params {
                    *param = crate::symbol_resolver::specialize_signature_input_type(
                        source,
                        *param,
                        substitutions,
                    );
                }
                *ret = crate::symbol_resolver::specialize_signature_output_type(
                    source,
                    *ret,
                    substitutions,
                );
            }
        }
    }

    pub(super) fn preserved_unbound_ret(&self, source: &dyn SymbolSource) -> Ty {
        let bindings = match self {
            Self::Member { bindings, .. } | Self::Extension { bindings, .. } => bindings,
            Self::MemberExtension { .. } => return self.ret(),
        };
        let Some(generic) = self.generic_sig() else {
            return self.ret();
        };
        crate::symbol_resolver::specialize_signature_output_type(source, generic.ret, bindings)
    }
}
