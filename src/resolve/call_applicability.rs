//! Syntax-aware applicability shared by all semantic callable candidates.

use super::*;

/// The per-argument view of a call site used during overload scoring: the argument expressions,
/// whatever types are known so far, their labels, and whether the last one is a trailing lambda.
/// All four are indexed by the same argument position.
#[derive(Clone, Copy)]
pub(super) struct ArgSlots<'a> {
    pub(super) args: &'a [ExprId],
    pub(super) partial_arg_tys: &'a [Option<Ty>],
    pub(super) arg_names: Option<&'a [Option<String>]>,
    pub(super) trailing_lambda: bool,
}

/// Applicability facts shared by member and receiver-less calls. `rank` is deliberately independent
/// of declaration origin; `sam_signatures` preserves the exact adaptation selected for each lambda.
pub(super) struct CallCandidateScore {
    pub(super) rank: (usize, std::cmp::Reverse<usize>, bool),
    pub(super) sam_signatures: Vec<Option<crate::symbol_resolver::SamSignature>>,
    /// Every checked lambda body's result fits its parameter. Applicability never depends on
    /// it; only a refinable most-specific tie consults it.
    pub(super) lambda_result_fits: bool,
    /// An argument is a result-only producer whose result class no input relates to its
    /// parameter's class. The candidate stays for a lone-candidate report, but an overload the
    /// result does reach replaces it.
    pub(super) unreachable_result: bool,
    /// An argument is a bare name the call postponed for context-sensitive resolution, and this
    /// candidate's parameter classifier supplies no member of that name. kotlinc cannot resolve the
    /// argument against this candidate, so an overload whose parameter does supply it replaces it.
    pub(super) context_name_unresolved: bool,
    /// A callable-reference argument reaches a `Unit`-returning function parameter only because
    /// that parameter discards the reference's own non-`Unit` result. kotlinc ranks such an
    /// adapted candidate below one that takes the reference as it is.
    pub(super) discards_reference_result: bool,
}

/// Receiver application and argument mapping keep separate declaration coordinates. Only source
/// admission uses this view; the applied parameter vector still owns ranking and array packing.
pub(super) struct DeclarationInputs<'a> {
    pub(super) declaration: &'a crate::libraries::SourceInputDeclaration,
    pub(super) bindings: &'a crate::symbol_resolver::GSigBinds,
    pub(super) parameter_indices: &'a [usize],
}

/// A candidate's value parameters as declared over its own call variables, aligned with the
/// scored shape. kotlinc ranks applicable candidates by declaration specificity, never by how
/// inference instantiated them: an argument fits a parameter declared as the candidate's own bare
/// type variable exactly only because that variable was inferred from it, so such a fit is not
/// the exact-argument evidence that outranks another candidate. `check(x: T)` therefore ties with
/// `check(x: List<E>)` and `check(x: CharSequence)` until specificity compares the declarations.
#[derive(Clone, Copy)]
pub(super) struct DeclaredParameters<'a> {
    pub(super) params: &'a [Ty],
    pub(super) formals: &'a [crate::types::TyParamName],
}

impl DeclaredParameters<'_> {
    /// Whether shape parameter `parameter` is declared as one of the candidate's own type
    /// variables. `reads_element` says the argument is one packed vararg element, so the declared
    /// element type is compared; a spread or named vararg argument is measured by the whole array.
    fn names_own_variable(&self, parameter: usize, reads_element: bool) -> bool {
        let Some(&declared) = self.params.get(parameter) else {
            return false;
        };
        let declared = if reads_element {
            declared.array_read_elem()
        } else {
            Some(declared)
        };
        declared
            .and_then(|declared| declared.non_null().ty_param_name())
            .is_some_and(|name| crate::types::declares_formal(self.formals, name))
    }
}

impl CallCandidateScore {
    /// A candidate whose arguments fit with no lambda result or producer evidence to weigh.
    pub(super) fn fitting(rank: (usize, std::cmp::Reverse<usize>, bool)) -> Self {
        Self {
            rank,
            sam_signatures: Vec::new(),
            lambda_result_fits: true,
            unreachable_result: false,
            context_name_unresolved: false,
            discards_reference_result: false,
        }
    }

    pub(super) fn uses_sam_conversion(&self) -> bool {
        self.sam_signatures.iter().any(Option::is_some)
    }
}

/// The integer conversions Kotlin permits at an argument boundary. A typed nonliteral is
/// never interchangeable with another numeric type merely because both have scalar carriers.
pub(super) fn integer_argument_adapts(
    checker: &Checker<'_>,
    argument: ExprId,
    expected: Ty,
    actual: Ty,
    implicit_coercion: bool,
) -> bool {
    call_arg_kind(checker.file, argument, actual).adapts_integer_literal_to(expected)
        || checker.implicit_integer_coercion_applies(argument, expected, implicit_coercion)
}

/// Score one semantic call shape against syntax-aware partial arguments.
///
/// This is the sole applicability primitive for source/module member planning and receiver-less
/// SAM arbitration. It accepts only parameter and [`CallSig`] facts, so adding another declaration
/// provider cannot produce another scoring implementation. Lambda literal and spread provenance
/// remain explicit because those are properties of the call syntax, not of the provider.
pub(super) fn score(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    params: &[Ty],
    call_sig: &CallSig,
    slots: ArgSlots<'_>,
) -> Option<CallCandidateScore> {
    score_with_declaration(checker, scope, params, call_sig, slots, None, None)
}

pub(super) fn score_with_declaration(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    params: &[Ty],
    call_sig: &CallSig,
    slots: ArgSlots<'_>,
    declaration: Option<DeclarationInputs<'_>>,
    declared: Option<DeclaredParameters<'_>>,
) -> Option<CallCandidateScore> {
    let ArgSlots {
        args,
        partial_arg_tys,
        arg_names,
        trailing_lambda,
    } = slots;
    let declared_bindings = declaration.as_ref().map(|inputs| {
        let mut bindings = inputs.bindings.clone();
        bindings.extend(inputs.declaration.receiver_bindings.clone());
        bindings
    });
    let sam_signatures = std::cell::RefCell::new(vec![None; args.len()]);
    let lambda_result_mismatch = std::cell::Cell::new(false);
    let context_name_unresolved = std::cell::Cell::new(false);
    let unreachable_result_seen = std::cell::Cell::new(false);
    let discards_reference_result = std::cell::Cell::new(false);
    let record_sam = |source: usize, expected: Ty| {
        let signature = checker.semantic_sam_signature(expected)?;
        *sam_signatures.borrow_mut().get_mut(source)? = Some(signature);
        Some(())
    };
    // The result a receiver-less reference produces is candidate evidence for a function-typed
    // parameter: a candidate whose function result the named callable cannot produce is a misfit
    // for an `OverloadResolutionByLambdaReturnType` tie to drop. One check serves every point at
    // which the candidate's function type becomes known.
    let note_reference_result = |argument: ExprId, function_ty: Ty| {
        if let (
            Expr::CallableRef {
                receiver: None,
                name,
            },
            TyKind::Fun(function),
        ) = (checker.file.expr(argument), function_ty.non_null().kind())
        {
            let fits = checker
                .unqualified_callable_reference_result_fits(scope, name, function)
                .unwrap_or(true);
            lambda_result_mismatch.set(lambda_result_mismatch.get() || !fits);
        }
    };
    // A positional, unspread argument of the vararg slot is one packed element, measured by the
    // declared element type; a spread or named one is measured by the whole array.
    let reads_vararg_element = |parameter: usize, argument: ExprId, source: usize| {
        call_sig.vararg_index == Some(parameter)
            && !checker.file.is_spread_arg(argument)
            && !arg_names
                .and_then(|names| names.get(source))
                .is_some_and(Option::is_some)
    };
    // Candidate scoring receives the expression as well as its runtime type so every module
    // call shape (positional, named, defaulted, and vararg) consults the same literal adaptation
    // carried by `CallArgKind`.
    let score = |parameter: usize, expected: Ty, actual: Ty, argument: ExprId, source: usize| {
        let expected = checker.declared_function_semantic_type(expected);
        note_reference_result(argument, expected);
        let semantic_actual = checker.argument_type_for_expected(scope, argument, actual, expected);
        let semantic_actual =
            super::receiver_capture::projection_capture::CallCaptures::new(&checker.fed_source())
                .operand_beside(expected, semantic_actual);
        let semantic_actual = checker
            .unit_coerced_lambda_type(argument, expected, semantic_actual)
            .unwrap_or(semantic_actual);
        // A provisional declaration result cannot reject a shaped candidate before the
        // signature engine demands and finalizes it.
        if expected.mentions_pending() || semantic_actual.mentions_pending() {
            return Some(0);
        }
        if let Some(inputs) = declaration.as_ref() {
            let ordinal = *inputs.parameter_indices.get(parameter)?;
            let raw = inputs.declaration.declared_input(ordinal)?;
            let raw = if reads_vararg_element(parameter, argument, source) {
                raw.array_read_elem().unwrap_or(raw)
            } else {
                raw
            };
            let (input, projection) = crate::symbol_resolver::instantiate_input_slot(
                &checker.fed_source(),
                Some(&inputs.declaration.signature),
                raw,
                declared_bindings.as_ref().expect("declaration bindings"),
                crate::symbol_resolver::UnboundSpecialization::Preserve,
            );
            // The candidate's own function parameter, with the bindings its receiver and
            // earlier arguments already fixed, is what the reference's result is measured by.
            note_reference_result(argument, input);
            if projection.is_some()
                && !checker.receiver_is_assignable(semantic_actual, input)
                && !checker.call_result_can_bind_expected(argument, input)
            {
                return None;
            }
        }
        // A nested call whose own inputs solved every type argument (`T` of
        // `BuilderNode().apply {}` from its receiver) has real lower bounds, so an expectation
        // may only widen its result, never replace it; an unsolved variable is still open.
        let contextual_call_result = if checker.nested_call_type_arguments_solved(scope, argument) {
            checker.argument_result_may_bind_expected(scope, argument, expected)
        } else {
            checker.call_result_can_bind_expected(argument, expected)
        };
        // A collection literal is an expected-type-dependent expression. Its expectation-free
        // probe deliberately materializes the language fallback (`List<T>`), but that probe is
        // not applicability evidence against a candidate whose parameter supplies an array or
        // a classifier factory. Admit the candidate from the semantic target strategy here;
        // the selected-call seam below rechecks the literal and commits the exact `of`/factory
        // target. Treating the provisional `List<T>` as final rejects the enclosing callable
        // before its parameter can participate at all.
        let contextual_collection_literal =
            checker.file.collection_literal_calls.contains(&argument.0)
                && checker.collection_literal_target_available(expected);
        let contextual_name = checker.context_sensitive_argument_matches(scope, argument, expected);
        if !contextual_name && checker.postponed_context_sensitive_name(argument).is_some() {
            context_name_unresolved.set(true);
        }
        crate::trace_compiler!(
            "expected_call",
            "score argument={argument:?} parameter={parameter} expected={expected:?} actual={semantic_actual:?} exact={}",
            call_sig
                .exact_params
                .get(parameter)
                .copied()
                .unwrap_or(false),
        );
        if (checker.postponed_call_mentions(expected)
            || checker.postponed_call_mentions(semantic_actual))
            && !call_constraints::postponed_argument_constraint_is_satisfiable(
                checker,
                expected,
                semantic_actual,
            )
        {
            return None;
        }
        // An unannotated lambda's expectation-free `Any` parameters are placeholders, not
        // fixed input types. Once explicit type arguments or earlier constraints expose a
        // concrete function slot, admit the candidate by the lambda's source arity and let the
        // selected-call commit recheck its body in that exact receiver/context/value scope.
        if checker.lambda_parameters_are_contextual(argument) {
            if let TyKind::Fun(expected_function) = expected.non_null().kind() {
                if !checker.contextual_lambda_accepts_function_shape(argument, expected_function) {
                    // Kotlin decides applicability from the lambda's declared parameter count
                    // before its body: a lambda of another arity is not an argument for this
                    // function shape, however the expectation-free probe typed its slots.
                    return None;
                }
                // Kotlin decides applicability before analyzing the lambda body, so the
                // checked result only marks this candidate for a refinement the selection
                // may apply to a most-specific tie (`flatMap { list }` fits
                // `(T) -> Iterable<R>`, not `(T) -> Sequence<R>`). A bare result variable
                // remains postponed; a constructed result such as `Sequence<R>` must already
                // have the right semantic outer type.
                let result_admitted = match semantic_actual.non_null().kind() {
                    TyKind::Fun(actual_function) => {
                        let fits = expected_function.ret == Ty::Unit
                            || actual_function.ret.mentions_error()
                            || checker
                                .receiver_is_assignable(actual_function.ret, expected_function.ret)
                            || expected_function.ret.non_null().is_ty_param();
                        lambda_result_mismatch.set(lambda_result_mismatch.get() || !fits);
                        true
                    }
                    TyKind::Error | TyKind::Pending => true,
                    _ => false,
                };
                if result_admitted {
                    return Some(2);
                }
            }
        }
        if contextual_collection_literal {
            return Some(2);
        }
        if contextual_name {
            return Some(2);
        }
        // A `@kotlin.NumericClass` conversion is never an exact fit: a candidate needing one ranks
        // below every candidate whose parameter takes the argument as it is.
        if checker.numeric_class_conversion(argument, actual, expected) {
            return Some(0);
        }
        // A lambda/function-shaped value is not nominally assignable to its SAM classifier;
        // the conversion is precisely what makes the argument applicable. Evaluate that
        // semantic conversion before the ordinary nominal rejection below. Its score remains
        // lower than a direct function/`Any` fit, preserving Kotlin's overload preference.
        // A value already assignable to this exact applied interface is an ordinary argument:
        // recording a conversion here would rank it below that direct fit and could select
        // the adapted overload.
        let sam_conversion = if checker.sam_argument_already_implements(argument, actual, expected)
        {
            None
        } else {
            let argument_kind = call_arg_kind(checker.file, argument, actual);
            let probe = if argument_kind.is_lambda_literal() {
                checker.lambda_probe_ty(argument).unwrap_or(actual)
            } else {
                actual
            };
            checker
                .sam_argument_fits(scope, expected, probe, argument)
                .then(|| record_sam(source, expected))
                .flatten()
        };
        if sam_conversion.is_some() {
            if checker.sam_discards_reference_result(scope, expected, argument) {
                discards_reference_result.set(true);
            }
            return Some(0);
        }
        // A lambda literal with declared parameter types still postpones its body, so only its
        // inputs decide applicability; its result is consulted as for an untyped lambda above.
        let semantic_actual = match (
            checker.file.expr(argument),
            semantic_actual.non_null().kind(),
            expected.non_null().kind(),
        ) {
            (Expr::Lambda { .. }, TyKind::Fun(actual), TyKind::Fun(expected)) => {
                let fits = checker.receiver_is_assignable(actual.ret, expected.ret)
                    || expected.ret == Ty::Unit;
                lambda_result_mismatch.set(lambda_result_mismatch.get() || !fits);
                actual.with_components(actual.params.clone(), expected.ret)
            }
            _ => semantic_actual,
        };
        if (!call_sig.parameter_admits(parameter, expected, semantic_actual)
            || (call_sig.vararg_index != Some(parameter)
                && checker.lexical_type_parameter_rejects(scope, expected, semantic_actual)))
            && !contextual_call_result
        {
            return None;
        }
        // A result-only producer is an ordinary fit for a parameter its result can bind. For any
        // other parameter (`emptyList()` against a function type) it stays a candidate, so a lone
        // one still reports the argument mismatch, but it ranks below every candidate that binds.
        let context_only_result = checker.argument_uses_context_only_result(scope, argument);
        // A producer whose result class no input can relate to the parameter's class does not
        // fit it, however open its type arguments are: `eq(mk())` with `mk(): Box<U>` never
        // reaches a parameter fixed to `Int?`. It stays a candidate, so a lone one still reports
        // the argument mismatch, but it ranks below an overload its result reaches. A spread or
        // named vararg array is measured by its elements, not by the array the producer returns.
        let whole_vararg_array = checker.file.is_spread_arg(argument)
            || (call_sig.vararg_index == Some(parameter)
                && arg_names
                    .and_then(|names| names.get(source))
                    .is_some_and(Option::is_some));
        let unreachable_result = context_only_result
            && !whole_vararg_array
            && (checker.context_only_result_infers_empty_intersection(argument, expected)
                || (!contextual_call_result
                    && !checker.context_only_result_reaches(argument, expected)));
        if unreachable_result {
            unreachable_result_seen.set(true);
            return Some(2);
        }
        context_only_result
            .then_some(usize::from(contextual_call_result))
            .or_else(|| {
                let fit = checker.member_argument_score(Some(scope), expected, semantic_actual)?;
                let inferred_fit = declared.is_some_and(|declared| {
                    declared.names_own_variable(
                        parameter,
                        reads_vararg_element(parameter, argument, source),
                    )
                });
                Some(if inferred_fit { fit.min(1) } else { fit })
            })
            // A nested call re-solved to the parameter's own classifier is an ordinary fit; one
            // whose result only an expected-type binding could reshape ranks below it.
            .or_else(|| {
                contextual_call_result.then(|| {
                    usize::from(checker.call_result_reapplies_its_classifier(argument, expected))
                })
            })
            .or_else(|| {
                checker
                    .unbound_call_result_signature(argument)
                    .is_some_and(|generic| {
                        crate::symbol_resolver::infer_generic_return_bindings(
                            &generic,
                            expected,
                            |actual, bound| checker.receiver_is_assignable(actual, bound),
                        )
                        .is_some()
                    })
                    .then_some(0)
            })
            .or_else(|| {
                expected
                    .non_null()
                    .is_fun()
                    .then(|| {
                        checker
                            .generic_function_constructor_arg_fits(
                                Some(scope),
                                expected,
                                semantic_actual,
                            )
                            .then_some(1)
                    })
                    .flatten()
            })
            .or_else(|| {
                integer_argument_adapts(
                    checker,
                    argument,
                    expected,
                    semantic_actual,
                    call_sig
                        .implicit_integer_coercion
                        .get(parameter)
                        .copied()
                        .unwrap_or(false),
                )
                .then_some(1)
            })
    };
    // A not-yet-checked lambda slot (a plan's partial pass leaves it untyped): a function-type
    // or erased-top parameter binds the lambda without conversion; a JAVA SAM parameter only
    // through the conversion (ranked lower, and only when the probe arity fits the SAM method);
    // anything else cannot take the lambda at all.
    let lambda_slot = |expected: Ty, argument: ExprId, source: usize| -> Option<usize> {
        let expected = checker.declared_function_semantic_type(expected);
        if !matches!(checker.file.expr(argument), Expr::Lambda { .. }) {
            // A postponed callable reference is candidate evidence once the candidate supplies
            // an exact function shape. Reject an outer overload whose parameter cannot select
            // the reference; otherwise two function-typed overloads remain falsely tied.
            return match checker.file.expr(argument) {
                Expr::CallableRef {
                    receiver: Some(receiver),
                    name,
                } if expected.non_null().is_fun() => {
                    let TyKind::Fun(expected_function) = expected.non_null().kind() else {
                        unreachable!("guarded function expectation")
                    };
                    match checker.receiver_qualified_callable_reference_adapts_to(
                        scope,
                        *receiver,
                        name,
                        expected_function,
                    ) {
                        Some(true) => Some(2),
                        Some(false) if expected.mentions_ty_param() => Some(0),
                        Some(false) => None,
                        None => Some(0),
                    }
                }
                // A receiver-less reference supplies a result classifier before any lambda body
                // would.
                Expr::CallableRef { receiver: None, .. } if expected.non_null().is_fun() => {
                    note_reference_result(argument, expected);
                    Some(2)
                }
                // A reference the SAM method's shape cannot take rules the candidate out, as a
                // function-typed parameter does.
                Expr::CallableRef { .. }
                    if !checker.sam_method_takes_reference(scope, argument, expected) =>
                {
                    None
                }
                _ => {
                    if checker.sam_discards_reference_result(scope, expected, argument) {
                        discards_reference_result.set(true);
                    }
                    Some(0)
                }
            };
        }
        if let TyKind::Fun(function) = expected.non_null().kind() {
            return checker
                .contextual_lambda_accepts_function_shape(argument, function)
                .then_some(2);
        }
        if expected.is_erased_top() {
            return Some(2);
        }
        let probe = checker.lambda_probe_ty(argument).unwrap_or(Ty::Error);
        if checker.sam_argument_fits(scope, expected, probe, argument) {
            record_sam(source, expected)?;
            Some(1)
        } else {
            None
        }
    };
    if call_sig.vararg {
        // A vararg is not necessarily the last declaration slot (`vararg xs, block`) and one
        // slot may represent several source expressions. Map every SOURCE index through the
        // common call-shape mapper, then score it against the declared vararg index. The former
        // `split_last` path made the trailing block the array and the generic slot path saw only
        // the first packed element, so valid non-last varargs depended on which syntax selected
        // the overload.
        let slots = map_call_sig_args_with_trailing(
            args,
            arg_names,
            params.len(),
            call_sig,
            trailing_lambda,
        )
        .ok()?;
        let parameters = call_argument_parameter_indices(
            args.len(),
            params.len(),
            arg_names,
            trailing_lambda,
            call_sig,
        )?;
        let vararg = call_sig.vararg_index?;
        let mut type_score = 0;
        for (source, (&argument, parameter)) in args.iter().zip(parameters).enumerate() {
            let Some(actual) = partial_arg_tys.get(source).copied().flatten() else {
                continue;
            };
            let declared = *params.get(parameter)?;
            let spread = checker.file.is_spread_arg(argument);
            if spread && parameter != vararg {
                return None;
            }
            let named = arg_names
                .and_then(|names| names.get(source))
                .is_some_and(Option::is_some);
            let (expected, actual) = if parameter == vararg {
                let element = declared.array_read_elem()?;
                let contributed = if spread || named {
                    actual.non_null().array_read_elem().unwrap_or(actual)
                } else {
                    actual
                };
                // Preserve the ordinary element-based vararg comparison. The sole exception is
                // an erased provisional array produced by a nested generic call whose element
                // has no generic structure of its own: only the full array expectation can type
                // `arrayOf("K")` as `Array<String>`. A structured element such as `Sink<Any>` is
                // already useful inference evidence and must not be widened contextually.
                let contextual_array = contributed.is_erased_top()
                    && element.type_args().is_empty()
                    && actual.non_null().array_elem().is_some()
                    && checker
                        .unbound_call_result_signature(argument)
                        .is_some_and(|generic| {
                            crate::symbol_resolver::infer_generic_return_bindings(
                                &generic,
                                declared,
                                |actual, bound| checker.receiver_is_assignable(actual, bound),
                            )
                            .is_some()
                        });
                if contextual_array {
                    (declared, actual)
                } else {
                    (element, contributed)
                }
            } else {
                (declared, actual)
            };
            type_score += score(parameter, expected, actual, argument, source)?;
        }
        return Some(CallCandidateScore {
            rank: (
                type_score,
                std::cmp::Reverse(slots.iter().filter(|slot| slot.is_none()).count()),
                false,
            ),
            sam_signatures: sam_signatures.into_inner(),
            lambda_result_fits: !lambda_result_mismatch.get(),
            discards_reference_result: discards_reference_result.get(),
            unreachable_result: unreachable_result_seen.get(),
            context_name_unresolved: context_name_unresolved.get(),
        });
    }
    if arg_names.is_none() && !trailing_lambda {
        if args
            .iter()
            .any(|argument| checker.file.is_spread_arg(*argument))
            || args.len() > params.len()
            || (args.len() < params.len()
                && (args.len()..params.len()).any(|index| !call_sig.param_has_default(index)))
        {
            return None;
        }
        let mut type_score = 0;
        for (index, (expected, actual)) in params.iter().zip(partial_arg_tys).enumerate() {
            match actual {
                Some(actual) => type_score += score(index, *expected, *actual, args[index], index)?,
                // A plan's untyped slot: fit the lambda by its probe so the plan types it
                // against the RIGHT candidate's parameter, not an arbitrary tied one.
                None => type_score += lambda_slot(*expected, args[index], index)?,
            }
        }
        return Some(CallCandidateScore {
            rank: (
                type_score,
                std::cmp::Reverse(params.len().saturating_sub(args.len())),
                true,
            ),
            sam_signatures: sam_signatures.into_inner(),
            lambda_result_fits: !lambda_result_mismatch.get(),
            discards_reference_result: discards_reference_result.get(),
            unreachable_result: unreachable_result_seen.get(),
            context_name_unresolved: context_name_unresolved.get(),
        });
    }
    let slots =
        map_call_sig_args_with_trailing(args, arg_names, params.len(), call_sig, trailing_lambda)
            .ok()?;
    let mut type_score = 0;
    for (parameter_index, argument) in slots.iter().enumerate() {
        let Some(argument) = argument else {
            continue;
        };
        let source_index = args.iter().position(|candidate| candidate == argument)?;
        let parameter = params.get(parameter_index)?;
        let is_vararg_slot = call_sig.vararg && Some(parameter_index) == call_sig.vararg_index;
        let spread = checker.file.is_spread_arg(*argument);
        if spread && !is_vararg_slot {
            return None;
        }
        let expected = if is_vararg_slot && !spread {
            parameter.array_read_elem().unwrap_or(Ty::Error)
        } else if is_vararg_slot {
            parameter.vararg_whole_array_expectation()
        } else {
            *parameter
        };
        match partial_arg_tys.get(source_index).copied().flatten() {
            Some(actual) => {
                type_score += score(parameter_index, expected, actual, *argument, source_index)?
            }
            None => type_score += lambda_slot(expected, *argument, source_index)?,
        }
    }
    Some(CallCandidateScore {
        rank: (
            type_score,
            std::cmp::Reverse(slots.iter().filter(|slot| slot.is_none()).count()),
            !call_sig.vararg,
        ),
        sam_signatures: sam_signatures.into_inner(),
        lambda_result_fits: !lambda_result_mismatch.get(),
        discards_reference_result: discards_reference_result.get(),
        unreachable_result: unreachable_result_seen.get(),
        context_name_unresolved: context_name_unresolved.get(),
    })
}

/// Keep the candidates `preferred` accepts, unless it accepts none: a ranking that only demotes a
/// candidate never leaves the call without one, so a lone demoted candidate still reports its own
/// mismatch. Every "kept only when it is the sole kind" step of overload selection is this rule.
pub(super) fn retain_preferred<T>(candidates: &mut Vec<T>, preferred: impl Fn(&T) -> bool) {
    if candidates.iter().any(&preferred) {
        candidates.retain(preferred);
    }
}

/// The result-reachability preferences of overload selection, in kotlinc's order: a candidate
/// whose result-only producer cannot reach its parameter's class, then one that takes a callable
/// reference only by discarding the reference's own result, is kept only when no other kind is.
/// Ordinary calls and member extensions both rank by this one operation.
pub(super) fn retain_result_preferred<T>(
    candidates: &mut Vec<T>,
    unreachable_result: impl Fn(&T) -> bool,
    discards_reference_result: impl Fn(&T) -> bool,
) {
    retain_preferred(candidates, |candidate| !unreachable_result(candidate));
    retain_preferred(candidates, |candidate| {
        !discards_reference_result(candidate)
    });
}

/// Under `+EagerLambdaAnalysis` a lambda's analyzed result discriminates the applicable
/// candidates before most-specific selection, as kotlinc's `EagerLambdaResolution` does: the
/// candidates the result does not fit are dropped while one still fits. Without the feature the
/// result takes part only in the specification's refinement of a tie.
pub(super) fn retain_eager_fits<T>(
    file: &crate::ast::File,
    applicable: &mut Vec<T>,
    fits: impl Fn(&T) -> bool,
) {
    if file.language.eager_lambda_analysis && applicable.iter().any(&fits) {
        applicable.retain(fits);
    }
}

/// The position of the call's one analyzed lambda (or receiver-less callable reference), the only
/// argument whose result can refine a selection by lambda return type.
fn analyzed_postponed_argument(
    file: &crate::ast::File,
    (args, arg_tys): (&[ExprId], &[Ty]),
) -> Option<usize> {
    let postponed = |argument: ExprId| {
        matches!(
            file.expr(argument),
            Expr::Lambda { .. } | Expr::CallableRef { receiver: None, .. }
        )
    };
    let mut lambdas = args
        .iter()
        .enumerate()
        .filter(|(_, &argument)| postponed(argument))
        .map(|(position, _)| position);
    let (Some(lambda), None) = (lambdas.next(), lambdas.next()) else {
        return None;
    };
    // Before the lambda is analyzed (a call's pre-lambda selection) a tie stays a tie. A
    // callable reference carries its result evidence in the candidates' misfit marks instead.
    let analyzed = matches!(file.expr(args[lambda]), Expr::CallableRef { .. })
        || arg_tys.get(lambda).is_some_and(|actual| {
            matches!(actual.non_null().kind(), TyKind::Fun(function) if !function.ret.mentions_error())
        });
    analyzed.then_some(lambda)
}

/// Whether every candidate's parameter for the lambda is a function type with the same inputs.
fn lambda_inputs_agree<T>(candidates: &[T], lambda: usize, params: impl Fn(&T) -> &[Ty]) -> bool {
    let inputs = |candidate: &T| match params(candidate).get(lambda)?.non_null().kind() {
        TyKind::Fun(function) => Some((
            function.params.clone(),
            function.context_count,
            function.has_receiver,
            function.suspend,
        )),
        _ => None,
    };
    let Some(first) = candidates.first().and_then(inputs) else {
        return false;
    };
    candidates
        .iter()
        .all(|candidate| inputs(candidate).as_ref() == Some(&first))
}

pub(super) fn refines_by_lambda_return(function: &crate::libraries::FunctionInfo) -> bool {
    function
        .callable
        .annotations
        .contains(&crate::types::type_name(
            "kotlin/OverloadResolutionByLambdaReturnType",
        ))
}

/// A tie of `@OverloadResolutionByLambdaReturnType` candidates whose analyzed lambda result fits
/// none of them is not final: Kotlin ranks the candidates that accept the result, so the
/// declarations the specificity passes dropped come back, minus the ones that misfit. `maxOf { it }`
/// on an `IntArray` leaves only the `Double` and `Float` forms most specific, and the generic form
/// they dropped is the one that fits. Nothing changes when no dropped candidate fits.
pub(super) fn restore_fitting_lambda_return_candidates<T>(
    file: &crate::ast::File,
    (args, arg_tys): (&[ExprId], &[Ty]),
    (tied, before): (&mut Vec<T>, Vec<T>),
    candidate: impl Fn(&T) -> (&crate::libraries::FunctionInfo, &[Ty], bool),
) {
    let Some(lambda) = analyzed_postponed_argument(file, (args, arg_tys)) else {
        return;
    };
    if tied.len() < 2
        || !lambda_inputs_agree(&before, lambda, |entry| candidate(entry).1)
        || !tied
            .iter()
            .any(|entry| refines_by_lambda_return(candidate(entry).0))
        || tied.iter().any(|entry| {
            let (function, _, fits) = candidate(entry);
            fits || !refines_by_lambda_return(function)
        })
    {
        return;
    }
    let mut restored = before
        .into_iter()
        .filter(|entry| {
            let (function, _, fits) = candidate(entry);
            fits || !refines_by_lambda_return(function)
        })
        .collect::<Vec<_>>();
    if !restored.is_empty() {
        std::mem::swap(tied, &mut restored);
    }
}

/// Kotlin's lambda-return refinement of a most-specific tie. It applies only when a tied
/// candidate is `@OverloadResolutionByLambdaReturnType`, the call has exactly one lambda literal,
/// and every tied parameter for it is a function type with the same inputs; once the lambda is
/// analyzed, the candidates whose checked lambda result does not fit are dropped, and the refined
/// set prefers unannotated candidates. Every other tie is left for the ordinary ambiguity.
pub(super) fn refine_lambda_tie<T>(
    file: &crate::ast::File,
    (args, arg_tys): (&[ExprId], &[Ty]),
    tied: &mut Vec<T>,
    candidate: impl Fn(&T) -> (&crate::libraries::FunctionInfo, &[Ty], bool),
) {
    let refines = refines_by_lambda_return;
    let Some(lambda) = analyzed_postponed_argument(file, (args, arg_tys)) else {
        return;
    };
    if tied.len() < 2
        || !tied.iter().any(|tie| refines(candidate(tie).0))
        || !lambda_inputs_agree(tied, lambda, |tie| candidate(tie).1)
        || !tied.iter().any(|tie| candidate(tie).2)
    {
        return;
    }
    tied.retain(|tie| candidate(tie).2);
    if tied.iter().any(|tie| !refines(candidate(tie).0)) {
        tied.retain(|tie| !refines(candidate(tie).0));
    }
}
