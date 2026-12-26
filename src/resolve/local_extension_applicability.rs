//! Applicability of a lexical local extension.
//!
//! The declaration stays generic. A call or a callable reference is a candidate only after its
//! receiver unifies through the federated symbol hierarchy and those bindings satisfy the
//! declaration's formal bounds. An inapplicable local extension leaves a same-named property
//! available. Formal bounds use the shared bound-admission contract; the receiver check stays
//! ordinary assignability.

use crate::ast::{ExprId, Stmt, StmtId};
use crate::libraries::GenericSig;
use crate::symbol_resolver::{
    generic_bindings_satisfy_bounds, instantiate_slot, unify_ty_from_symbols, GSigBinds,
    TypePosition, UnboundSpecialization,
};
use crate::symbol_source::SymbolSource;
use crate::types::{FnSig, Ty, TyKind};

use super::callable_reference_selection::AdaptedRefArgument;
use super::{Checker, CheckerScope, Signature};

pub(super) fn function_expectation(expected: Option<Ty>) -> Option<&'static FnSig> {
    match expected.map(Ty::kind) {
        Some(TyKind::Fun(function)) => Some(function),
        _ => None,
    }
}

/// One applicable local extension selected for a callable reference, with the shape the reference
/// exposes. An expectation-free reference carries the receiver specialization; a contextual
/// reference still applies the expected callable shape on top of the declaration.
pub(super) struct LocalExtensionReferenceCandidate {
    pub(super) statement: StmtId,
    pub(super) signature: Signature,
    receiver_rank: u32,
    declared_receiver: Ty,
    generic_receiver: bool,
    pub(super) parameters: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) adaptation: Option<(Vec<AdaptedRefArgument>, bool)>,
    /// Specialized declaration parameters in the target-slot order used by `adaptation`.
    adaptation_parameters: Vec<Ty>,
    pub(super) type_arguments: Box<[Ty]>,
}

enum LocalExtensionReferenceSelection {
    None,
    Selected(Box<LocalExtensionReferenceCandidate>),
    Ambiguous(Vec<LocalExtensionReferenceCandidate>),
}

impl LocalExtensionReferenceSelection {
    fn into_candidate(
        self,
    ) -> Result<Option<Box<LocalExtensionReferenceCandidate>>, Vec<LocalExtensionReferenceCandidate>>
    {
        match self {
            Self::Selected(candidate) => Ok(Some(candidate)),
            Self::None => Ok(None),
            Self::Ambiguous(candidates) => Err(candidates),
        }
    }
}

/// The specialized call shape of `signature` when `receiver` is a legal extension receiver.
///
/// A non-generic extension is unchanged when its declared receiver accepts `receiver`. A generic
/// extension unifies its receiver through applied supertypes (`Derived<U> : Base<U>` binds `T` in
/// `Base<T>.pick`), rejects a binding that violates a formal bound, and returns only the
/// specialized shape. `None` means this local extension is not a candidate. `bounds_admit` is the
/// shared formal-bound contract; `receiver_admits` is receiver assignability.
pub(super) fn applicable_local_extension_signature(
    source: &dyn SymbolSource,
    signature: &Signature,
    receiver: Ty,
    bounds_admit: impl FnMut(Ty, Ty) -> bool,
    receiver_admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<Signature> {
    applicable_local_extension_signature_with_bindings(
        source,
        signature,
        receiver,
        bounds_admit,
        receiver_admits,
    )
    .map(|(signature, _)| signature)
}

pub(super) fn applicable_local_extension_signature_with_bindings(
    source: &dyn SymbolSource,
    signature: &Signature,
    receiver: Ty,
    mut bounds_admit: impl FnMut(Ty, Ty) -> bool,
    mut receiver_admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<(Signature, GSigBinds)> {
    let Some(generic) = signature
        .generic_sig
        .as_ref()
        .filter(|generic| generic.receiver.is_some())
    else {
        let declared = signature.source_receiver?;
        return receiver_admits(receiver, declared)
            .then(|| (signature.clone(), GSigBinds::default()));
    };
    let mut bindings = GSigBinds::default();
    let declared_receiver = generic.receiver.expect("filtered generic receiver");
    unify_ty_from_symbols(source, declared_receiver, receiver, &mut bindings);
    // A call inside the function's own body passes its own type parameter on as the argument;
    // general unification ignores that identity pair, but the call still has its type argument.
    crate::symbol_resolver::member_specialization::preserve_receiver_identity_bindings(
        declared_receiver,
        receiver,
        &mut bindings,
    );
    if !generic_bindings_satisfy_bounds(generic, &bindings, &mut bounds_admit) {
        return None;
    }
    let selected = specialize_local_signature(source, signature, generic, &bindings);
    let declared = selected.source_receiver?;
    receiver_admits(receiver, declared).then_some((selected, bindings))
}

impl Checker<'_> {
    pub(super) fn selected_local_extension_reference(
        &mut self,
        expression: ExprId,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        expected: Option<&FnSig>,
        leading_receiver_in_expected: bool,
    ) -> Result<Option<Box<LocalExtensionReferenceCandidate>>, Ty> {
        match self
            .select_local_extension_reference(
                scope,
                name,
                receiver,
                expected,
                leading_receiver_in_expected,
            )
            .into_candidate()
        {
            Ok(candidate) => Ok(candidate),
            Err(candidates) => {
                Err(self.report_local_extension_reference_ambiguity(expression, name, &candidates))
            }
        }
    }

    fn report_local_extension_reference_ambiguity(
        &mut self,
        expression: ExprId,
        name: &str,
        candidates: &[LocalExtensionReferenceCandidate],
    ) -> Ty {
        let message = crate::diagnostic_wording::overload_resolution_ambiguity(
            candidates.iter().map(|candidate| {
                let Stmt::LocalFun(function) = self.file.stmt(candidate.statement) else {
                    unreachable!("a local-extension reference candidate must be a local function")
                };
                super::source_function_display(self.file, function, candidate.signature.ret)
            }),
        );
        self.diags
            .report_error(self.member_name_span(expression, name), message);
        Ty::Error
    }

    pub(super) fn local_extension_reference_adapts_to(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        expected: &FnSig,
        leading_receiver_in_expected: bool,
    ) -> bool {
        matches!(
            self.select_local_extension_reference(
                scope,
                name,
                receiver,
                Some(expected),
                leading_receiver_in_expected,
            ),
            LocalExtensionReferenceSelection::Selected(_)
        )
    }

    fn select_local_extension_reference(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        expected: Option<&FnSig>,
        leading_receiver_in_expected: bool,
    ) -> LocalExtensionReferenceSelection {
        let mut candidates = self.local_extension_reference_candidates(
            scope,
            name,
            receiver,
            expected,
            leading_receiver_in_expected,
        );
        let Some(nearest_receiver) = candidates
            .iter()
            .map(|candidate| candidate.receiver_rank)
            .min()
        else {
            return LocalExtensionReferenceSelection::None;
        };
        candidates.retain(|candidate| candidate.receiver_rank == nearest_receiver);

        // A repeated normalized fact for the same declaration is one candidate. Distinct local
        // declarations remain overloads even when adaptation erases their visible difference;
        // their specialized declared receiver and source parameter shape own that identity.
        let mut unique = Vec::<LocalExtensionReferenceCandidate>::new();
        for candidate in candidates {
            if unique.iter().any(|existing| {
                existing.statement == candidate.statement
                    && existing.declared_receiver == candidate.declared_receiver
                    && existing.generic_receiver == candidate.generic_receiver
                    && existing.signature.params == candidate.signature.params
                    && existing.ret == candidate.ret
                    && existing.signature.is_suspend() == candidate.signature.is_suspend()
            }) {
                continue;
            }
            unique.push(candidate);
        }
        let receiver_maximal = unique
            .iter()
            .enumerate()
            .filter_map(|(index, current)| {
                let dominated = unique.iter().enumerate().any(|(other_index, other)| {
                    if index == other_index {
                        return false;
                    }
                    if current.generic_receiver != other.generic_receiver {
                        return super::member_extension_selection::concrete_receiver_is_more_specific(
                            other.generic_receiver,
                            current.generic_receiver,
                        );
                    }
                    let other_receiver_is_subtype =
                        self.receiver_is_assignable(other.declared_receiver, current.declared_receiver);
                    let current_receiver_is_subtype =
                        self.receiver_is_assignable(current.declared_receiver, other.declared_receiver);
                    if other_receiver_is_subtype != current_receiver_is_subtype {
                        return other_receiver_is_subtype;
                    }
                    false
                });
                (!dominated).then_some(index)
            })
            .collect::<Vec<_>>();
        let maximal: Vec<usize> = if expected.is_some() {
            let specificity = receiver_maximal
                .iter()
                .map(|&index| {
                    let candidate = &unique[index];
                    super::callable_reference_selection::AdaptedReferenceSpecificity {
                        parameters: &candidate.adaptation_parameters,
                        plan: &candidate
                            .adaptation
                            .as_ref()
                            .expect("expected local reference has an adaptation plan")
                            .0,
                        is_vararg: candidate.signature.vararg_index.is_some(),
                    }
                })
                .collect::<Vec<_>>();
            super::callable_reference_selection::maximal_adapted_references(
                &specificity,
                |left_params, right_params| {
                    self.callable_ref_parameter_shape_at_least_as_specific(
                        left_params,
                        right_params,
                    )
                },
            )
            .into_iter()
            .map(|index| receiver_maximal[index])
            .collect()
        } else {
            receiver_maximal
                .iter()
                .copied()
                .filter(|&index| {
                    let current = &unique[index];
                    !receiver_maximal.iter().copied().any(|other_index| {
                        if index == other_index {
                            return false;
                        }
                        let other = &unique[other_index];
                        self.callable_ref_parameter_shape_at_least_as_specific(
                            &other.parameters,
                            &current.parameters,
                        ) && !self.callable_ref_parameter_shape_at_least_as_specific(
                            &current.parameters,
                            &other.parameters,
                        )
                    })
                })
                .collect()
        };
        match maximal.as_slice() {
            [selected] => {
                LocalExtensionReferenceSelection::Selected(Box::new(unique.swap_remove(*selected)))
            }
            _ => LocalExtensionReferenceSelection::Ambiguous(
                unique
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, candidate)| maximal.contains(&index).then_some(candidate))
                    .collect(),
            ),
        }
    }

    /// Local extensions applicable to `receiver::name` or `Receiver::name`.
    ///
    /// `leading_receiver_in_expected` is the unbound `Receiver::name` shape: the expected callable
    /// carries the receiver after its context parameters. A bound `value::name` reference compares
    /// the expected declaration parameters directly.
    fn local_extension_reference_candidates(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        expected: Option<&FnSig>,
        leading_receiver_in_expected: bool,
    ) -> Vec<LocalExtensionReferenceCandidate> {
        let source = self.fed_source();
        let receiver_mro = crate::symbol_resolver::ReceiverMro::new(&source, receiver);
        for overloads in self.lookup_local_fun_overload_rungs(scope, name) {
            let candidates = overloads
                .into_iter()
                .filter_map(|(statement, declared)| {
                    let receiver_domain = declared
                        .generic_sig
                        .as_ref()
                        .and_then(|generic| generic.receiver)
                        .or(declared.source_receiver)?;
                    let generic_receiver = declared.generic_sig.as_ref().is_some_and(|generic| {
                        crate::types::ty_mentions_param(receiver_domain, &generic.formals)
                    });
                    let (signature, receiver_bindings) =
                        applicable_local_extension_signature_with_bindings(
                            &source,
                            &declared,
                            receiver,
                            |actual, bound| self.generic_bound_admits(actual, bound),
                            |actual, expected| self.receiver_is_assignable(actual, expected),
                        )?;
                    let specialized_receiver = signature.source_receiver?;
                    let receiver_rank = receiver_mro.rank(&source, specialized_receiver)?;
                    let context_count = declared.context_count.min(signature.params.len());
                    let expected_values = expected.map(|expected| {
                        let mut values = expected.params.to_vec();
                        if leading_receiver_in_expected {
                            values.get(context_count)?;
                            values.remove(context_count);
                        }
                        Some(values)
                    });
                    if matches!(expected_values, Some(None)) {
                        return None;
                    }
                    let expected_values = expected_values.flatten();
                    let (value_parameters, ret, call_sig, type_arguments) = match expected {
                        Some(expected) => {
                            let specialized = self.contextual_local_function_reference_shape(
                                &declared,
                                Some(receiver),
                                expected_values.as_deref()?,
                                expected.ret,
                                0,
                            )?;
                            (
                                specialized.params,
                                specialized.ret,
                                Some(specialized.call_sig),
                                specialized.type_arguments.into_boxed_slice(),
                            )
                        }
                        // Without an expected shape there is no adaptation to plan.
                        None => (
                            signature.params.clone(),
                            signature.ret,
                            None,
                            super::local_call_applicability::bound_local_type_arguments(
                                &declared,
                                &receiver_bindings,
                            ),
                        ),
                    };
                    let parameters = if leading_receiver_in_expected {
                        let mut parameters = value_parameters.clone();
                        parameters.insert(context_count.min(parameters.len()), receiver);
                        parameters
                    } else {
                        value_parameters.clone()
                    };
                    let adaptation = expected.map(|expected| {
                        if leading_receiver_in_expected {
                            let expected_receiver = *expected.params.get(context_count)?;
                            if !self.receiver_is_assignable(expected_receiver, receiver) {
                                return None;
                            }
                        }
                        if (declared.is_suspend() && !expected.suspend)
                            || (expected.ret != Ty::Unit
                                && !self.receiver_is_assignable(ret, expected.ret))
                        {
                            return None;
                        }
                        let mut plan = self.callable_ref_parameter_plan(
                            &value_parameters,
                            call_sig.as_ref()?,
                            expected_values.as_deref()?,
                        )?;
                        if leading_receiver_in_expected {
                            super::callable_reference_selection::shift_plan_values_from(
                                &mut plan,
                                context_count,
                                1,
                            );
                        }
                        Some((plan, expected.suspend && !declared.is_suspend()))
                    });
                    if matches!(adaptation, Some(None)) {
                        return None;
                    }
                    Some(LocalExtensionReferenceCandidate {
                        statement,
                        signature,
                        receiver_rank,
                        declared_receiver: receiver_domain,
                        generic_receiver,
                        parameters,
                        ret,
                        adaptation: adaptation.flatten(),
                        adaptation_parameters: value_parameters,
                        type_arguments,
                    })
                })
                .collect::<Vec<_>>();
            if !candidates.is_empty() {
                return candidates;
            }
        }
        Vec::new()
    }
}

/// Apply a local callable's own generic bindings to its call-site signature. The
/// declaration remains generic; only the selected call shape is specialized (`Base<T>` on
/// `Derived<String>` yields `T := String` when `Derived<U> : Base<U>`).
pub(super) fn specialize_local_signature(
    source: &dyn SymbolSource,
    signature: &Signature,
    generic: &GenericSig,
    bindings: &GSigBinds,
) -> Signature {
    let mut selected = signature.clone();
    selected.params = generic
        .params
        .iter()
        .map(|parameter| {
            instantiate_slot(
                source,
                Some(generic),
                *parameter,
                bindings,
                TypePosition::In,
                UnboundSpecialization::Preserve,
            )
        })
        .collect();
    selected.ret = instantiate_slot(
        source,
        Some(generic),
        generic.ret,
        bindings,
        TypePosition::Out,
        UnboundSpecialization::Preserve,
    );
    selected.source_receiver = generic.receiver.map(|declared| {
        instantiate_slot(
            source,
            Some(generic),
            declared,
            bindings,
            TypePosition::Invariant,
            UnboundSpecialization::Preserve,
        )
    });
    selected.lambda_param_types = selected
        .params
        .iter()
        .map(|parameter| match parameter.kind() {
            TyKind::Fun(function) => function.params.clone(),
            _ => Vec::new(),
        })
        .collect();
    selected
}
