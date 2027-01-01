//! The postponed-producer round shared by every call kind.
//!
//! A nested generic producer argument (`idF()` in `Mapped(values, idF())`, `mapNotNullTo(mutableSetOf())
//! { .. }`) is itself an inference problem whose result is one more constraint on the enclosing
//! call. Function calls and constructors run the same round over their semantic signature: the
//! producer is solved against the parameter's current expectation, its result constrains the
//! outer formals, and a bare outer variable takes the common supertype of the lower bounds.

use super::*;
use crate::libraries::GenericSig;

/// One postponed producer argument and the declaration parameter that receives it.
pub(super) struct PostponedProducerInput {
    pub(super) argument: ExprId,
    /// The declaration's parameter index, after any argument-to-parameter mapping.
    pub(super) parameter: usize,
    /// A spread or named array is the whole vararg array; any other argument is one element.
    pub(super) whole_array: bool,
}

/// What the enclosing call has already established.
pub(super) struct PostponedProducerContext<'a> {
    pub(super) call: ExprId,
    pub(super) signature: &'a GenericSig,
    pub(super) type_args: &'a [Ty],
    pub(super) receiver_bindings: &'a crate::symbol_resolver::GSigBinds,
    pub(super) expected_result_bindings: Option<&'a crate::symbol_resolver::GSigBinds>,
    pub(super) vararg_index: Option<usize>,
}

impl Checker<'_> {
    pub(super) fn apply_postponed_producers(
        &self,
        context: &PostponedProducerContext<'_>,
        inputs: &[PostponedProducerInput],
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) {
        let source = self.fed_source();
        let signature = context.signature;
        let builder_bounds = self.builder_receiver_formal_bounds(context, inputs, bindings);
        for input in inputs {
            let PostponedProducerInput {
                argument,
                parameter,
                whole_array,
            } = *input;
            let Some(generic_sig) = self.unbound_contextual_result_signature(argument) else {
                continue;
            };
            let Some(&declared_parameter) = signature.params.get(parameter) else {
                continue;
            };
            // A spread or named array is the whole vararg array; any other argument is one
            // element. The parameter view and the constraint below must agree on that.
            let declared_parameter = if context.vararg_index == Some(parameter) && !whole_array {
                declared_parameter
                    .array_read_elem()
                    .unwrap_or(declared_parameter)
            } else {
                declared_parameter
            };
            let open_formal = nested_producer_bindings::open_variable(
                signature,
                context.type_args,
                declared_parameter,
            );
            // An open outer variable that neither another argument, the expected result nor a
            // declared bound constrains learns nothing from a producer whose own variable is
            // open too: both stay postponed until an enclosing call's expectation fixes them.
            if open_formal.is_some_and(|formal| {
                !bindings.contains_key(formal)
                    && !context
                        .expected_result_bindings
                        .is_some_and(|result| result.contains_key(formal))
                    && !nested_producer_bindings::has_declared_bound(signature, formal)
            }) {
                continue;
            }
            // A function parameter's open result variable is a lower bound the producer joins,
            // not a rigid type it must produce: the expectation leaves it open.
            let result_formal = nested_producer_bindings::open_result_variable(
                signature,
                context.type_args,
                declared_parameter,
            )
            .filter(|_| open_formal.is_none());
            let mut expectation_bindings = bindings.clone();
            expectation_bindings.extend(builder_bounds.iter().map(|(&formal, &ty)| (formal, ty)));
            if let Some(formal) = result_formal {
                expectation_bindings.remove(formal);
            }
            let nested_expected = nested_producer_bindings::producer_expectation(
                signature,
                context.type_args,
                &expectation_bindings,
                declared_parameter,
            );
            crate::trace_compiler!(
                "resolve",
                "postponed argument call={:?} parameter={parameter} expected={nested_expected:?} generic_ret={:?}",
                context.call,
                generic_sig.ret,
            );
            let concrete_nested =
                match crate::symbol_resolver::nested_result_from_concrete_parameter(
                    &generic_sig,
                    nested_expected,
                    &signature.formals,
                    |actual, bound| self.receiver_is_assignable(actual, bound),
                ) {
                    Ok(result) => result,
                    Err(()) => continue,
                };
            let mut nested_bindings = if concrete_nested.is_some() {
                crate::symbol_resolver::GSigBinds::default()
            } else {
                match crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                    &source,
                    &generic_sig,
                    nested_expected,
                    |actual, bound| self.receiver_is_assignable(actual, bound),
                ) {
                    Some(bindings) => bindings,
                    // The outer input may itself still be an inference variable. It cannot
                    // constrain the nested producer yet, so Kotlin uses the nested call's bottom
                    // instantiation and lets that concrete result constrain the outer variable.
                    // A concrete but incompatible expectation remains a real failure.
                    // With no concrete outer expectation, a nested producer contributes its
                    // proper unconstrained result. That shared operation keeps concrete bounds
                    // and prevents declaration-private variables from escaping this call.
                    None if nested_expected.mentions_ty_param() => {
                        crate::symbol_resolver::unconstrained_result_bindings(&generic_sig)
                    }
                    // An outer variable typed only by another argument's lower bound is not
                    // fixed yet: the nested result becomes a second lower bound, and the
                    // variable their common supertype.
                    None if open_formal.is_some() => {
                        let upper = open_formal.and_then(|formal| {
                            context.expected_result_bindings?.get(formal).copied()
                        });
                        match nested_producer_bindings::open_variable_bindings(
                            &source,
                            &generic_sig,
                            nested_expected,
                            upper,
                            |actual, bound| self.receiver_is_assignable(actual, bound),
                        ) {
                            Some(bindings) => bindings,
                            None => continue,
                        }
                    }
                    None => continue,
                }
            };
            nested_producer_bindings::enforce_declared_bounds(
                &generic_sig,
                &mut nested_bindings,
                |actual, bound| self.receiver_is_assignable(actual, bound),
            );
            crate::trace_compiler!(
                "resolve",
                "postponed argument call={:?} parameter={parameter} nested_bindings={nested_bindings:?}",
                context.call,
            );
            let nested_actual = concrete_nested.unwrap_or_else(|| {
                crate::symbol_resolver::ty_subst_keep_unbound(generic_sig.ret, &nested_bindings)
            });
            let nested_constraints =
                crate::symbol_resolver::infer_generic_call_constraints_from_symbols(
                    &source,
                    signature,
                    [(parameter, nested_actual, whole_array)],
                    context.vararg_index,
                );
            let mut inferred_nested = nested_constraints.bindings;
            // A formal reached only through an input projection has no lower/equality
            // evidence. The nested producer contributes Kotlin's most-specific bottom
            // solution here; its readable upper is a bound, not a concrete outer binding.
            // An expected result is evidence of its own: the bottom must not displace it.
            for formal in nested_constraints.upper_only {
                let formal = crate::types::TyParamName::new(&formal);
                if context
                    .expected_result_bindings
                    .is_some_and(|result| result.contains_key(formal.as_str()))
                {
                    continue;
                }
                inferred_nested.entry(formal).or_insert(Ty::Nothing);
            }
            // The producer's result is a lower bound for a bare outer variable.
            if open_formal.is_some() || result_formal.is_some() {
                nested_producer_bindings::join_lower_bounds(
                    &source,
                    signature,
                    context.receiver_bindings,
                    bindings,
                    &mut inferred_nested,
                    result_formal,
                );
            }
            crate::trace_compiler!(
                "resolve",
                "postponed argument call={:?} parameter={parameter} nested_actual={nested_actual:?} outer_bindings={inferred_nested:?}",
                context.call,
            );
            let equalities = self.equalities_within_expected_result(
                context,
                declared_parameter,
                bindings,
                &inferred_nested,
            );
            crate::symbol_resolver::merge_call_argument_bindings(
                &source,
                signature,
                context.type_args,
                context.receiver_bindings,
                bindings,
                inferred_nested,
            );
            for (formal, actual) in equalities {
                bindings.insert(formal, actual);
            }
        }
    }

    /// Formals the producer's result fixes exactly, below what an expected supertype supplied.
    ///
    /// An expected result that the declared return only reads (`R` returned as `R`) bounds `R`
    /// from above. A producer received where `R` is invariant (`Collector<T, A, R>`) states `R`'s
    /// value, so that value replaces the bound it fits.
    fn equalities_within_expected_result(
        &self,
        context: &PostponedProducerContext<'_>,
        declared_parameter: Ty,
        bindings: &crate::symbol_resolver::GSigBinds,
        inferred: &crate::symbol_resolver::GSigBinds,
    ) -> Vec<(crate::types::TyParamName, Ty)> {
        let Some(expected) = context.expected_result_bindings else {
            return Vec::new();
        };
        let source = self.fed_source();
        let invariant = |shape: Ty, formal: &str| {
            crate::symbol_resolver::formal_variance_in_type(&source, shape, formal)
                == Some(crate::types::TypeVariance::Invariant)
        };
        context
            .signature
            .formals
            .iter()
            .enumerate()
            .filter_map(|(index, formal)| {
                // A written type argument or the receiver already fixes the formal.
                let written = context
                    .type_args
                    .get(index)
                    .is_some_and(|argument| *argument != Ty::Error);
                if written || context.receiver_bindings.contains_key(formal.as_str()) {
                    return None;
                }
                let upper = *expected.get(formal.as_str())?;
                let actual = *inferred.get(formal.as_str())?;
                (bindings.get(formal.as_str()) == Some(&upper)
                    && actual != upper
                    && actual != Ty::Nothing
                    && invariant(declared_parameter, formal.as_str())
                    && !invariant(context.signature.ret, formal.as_str())
                    && self.receiver_is_assignable(actual, upper))
                .then(|| (crate::types::TyParamName::new(formal.as_str()), actual))
            })
            .collect()
    }
}

impl Checker<'_> {
    /// The call's formals that only producer arguments reach and whose declared bound is a type
    /// the builder receiver is applied to (`Inv<T>.yieldAll<S : T>(Inv<S>)`), each with the
    /// bound it is fixed at. Outside a builder such a formal has no information and is reported.
    fn builder_receiver_formal_bounds(
        &self,
        context: &PostponedProducerContext<'_>,
        inputs: &[PostponedProducerInput],
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> crate::symbol_resolver::GSigBinds {
        let signature = context.signature;
        let calls = &self.postponed_diagnostics.builder_receiver_calls;
        if signature
            .formal_bounds
            .iter()
            .flatten()
            .any(|&bound| self.postponed_call_mentions(bound))
        {
            calls.borrow_mut().insert(context.call);
        }
        let mut fixed = crate::symbol_resolver::GSigBinds::default();
        if !calls.borrow().contains(&context.call) {
            return fixed;
        }
        for (index, formal) in signature.formals.iter().enumerate() {
            let own = &signature.formals[index..=index];
            let formal = crate::types::TyParamName::new(formal);
            if bindings.contains_key(&formal) {
                continue;
            }
            let Some(&bound) = signature
                .formal_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
            else {
                continue;
            };
            let only_producers = signature.params.iter().enumerate().all(|(parameter, &ty)| {
                !ty_mentions_param(ty, own)
                    || inputs.iter().any(|input| input.parameter == parameter)
            });
            if only_producers && !ty_mentions_param(bound, &signature.formals) {
                fixed.insert(formal, bound);
            }
        }
        fixed
    }
}
