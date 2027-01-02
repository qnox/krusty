//! Instantiating one member-extension declaration against a call: binding its method formals from
//! the extension receiver, explicit type arguments and argument types, then scoring applicability.
//! Candidate collection and selection over the instantiated shapes live in
//! `member_extension_selection`.

use super::*;

/// The caller-owned views a member-extension selection consults: how implicit context arguments
/// are found, and how source arguments are inspected and scored. Signature solving has no
/// expressions, so it supplies probes that never dereference argument syntax.
#[derive(Clone, Copy)]
pub(crate) struct MemberExtensionProbes<'p> {
    pub(super) explicit_context_arguments: bool,
    /// Variables owned by an active postponed-call frame. A nested candidate may expose them in an
    /// applied parameter but must not consume their constraints before the owning frame sees them.
    pub(super) deferred_type_variables: &'p [crate::types::TyParamName],
    pub(super) select_context_arguments: &'p ContextArgumentSelector<'p>,
    pub(super) is_spread_arg: &'p dyn Fn(usize) -> bool,
    pub(super) unit_coerced_lambda: &'p dyn Fn(usize, Ty, Ty) -> Option<Ty>,
    pub(super) score_candidate: &'p CandidateScorer<'p>,
    /// Signature solving has no body-local classifiers, so it supplies none.
    pub(super) body_local: Option<&'p member_extension_declarations::BodyLocalCallables>,
}

/// Scores one candidate's parameters against the call's argument slots; `None` is inapplicable.
pub(super) type CandidateScorer<'s> =
    dyn Fn(&[Ty], &CallSig, ArgSlots<'_>) -> Option<CallCandidateScore> + 's;

/// Instantiate one member-extension shape against a call: bind method formals from the receiver and
/// the argument types, then score applicability. Argument SYNTAX is reached only through the
/// caller-supplied probes, so a caller with no expressions (signature solving in Pass 1, where the
/// only member-extension reads are zero-argument) passes probes that are never consulted.
pub(super) fn instantiate_member_extension_with(
    source: &dyn SymbolSource,
    probes: MemberExtensionProbes<'_>,
    result_constraint: CallResultConstraint,
    inference_bindings: Option<&crate::symbol_resolver::GSigBinds>,
    shape: &MemberExtensionFunctionShape,
    call: MemberExtensionCall<'_>,
) -> Option<InstantiatedMemberExtension> {
    let MemberExtensionProbes {
        explicit_context_arguments,
        deferred_type_variables,
        select_context_arguments,
        is_spread_arg,
        unit_coerced_lambda,
        score_candidate,
        body_local: _,
    } = probes;
    let MemberExtensionCall {
        extension_receiver,
        name,
        args,
        partial_arg_tys,
        arg_names,
        explicit_type_args,
        trailing_lambda,
    } = call;
    let function = &shape.function;
    let generic = function.signature.generic_sig.as_ref();
    let method_type_params = generic
        .map(|signature| signature.formals.iter().enumerate().collect::<Vec<_>>())
        .unwrap_or_default();
    if !generic.map_or(explicit_type_args.is_empty(), |signature| {
        signature.admits_explicit_type_arguments(explicit_type_args.len())
    }) {
        return None;
    }
    let mut full_call_sig = function.signature.call_sig();
    full_call_sig.reified_type_parameter_ordinals =
        function.reified_type_parameter_ordinals.clone();
    let mut bindings = shape.class_bindings.clone();
    let mut lower_inputs = HashMap::default();
    for (_, parameter) in &method_type_params {
        bindings.remove((*parameter).as_str());
    }
    if let Some(inference_bindings) = inference_bindings {
        for (_, parameter) in &method_type_params {
            if let Some(actual) = inference_bindings.get((*parameter).as_str()) {
                bindings.insert(crate::types::TyParamName::new(parameter), *actual);
            }
        }
    }
    for ((_, parameter), argument) in method_type_params.iter().zip(explicit_type_args) {
        bindings.insert(crate::types::TyParamName::new(parameter), *argument);
    }
    // Both receiver and parameter inference consume the provider-normalized semantic signature.
    // The same `Ty::TyParam` unifier therefore handles source syntax and decoded metadata; neither
    // path needs to retain or reconstruct a provider-specific spelling. A receiver whose classifier
    // differs from the declared one constrains the formals through its applied supertype, as an
    // ordinary extension receiver does (`List<String>` binds `T` of `Iterable<T>`).
    let declared_receiver = generic
        .and_then(|signature| signature.receiver)
        .unwrap_or(function.receiver_ty);
    intersection_inference::record_direct_lower_input(
        generic,
        declared_receiver,
        extension_receiver,
        &mut lower_inputs,
    );
    let bound_before_receiver = bindings.clone();
    crate::symbol_resolver::unify_receiver_from_symbols(
        source,
        declared_receiver,
        extension_receiver,
        &mut bindings,
    );
    // The receiver's own evidence. A formal it reaches only covariantly (`Assert<out T>`) is a
    // lower bound that an argument's lower bound joins at their common supertype; an invariant
    // occurrence stays an equality (`merge_call_argument_bindings`).
    let receiver_bindings = bindings
        .iter()
        .filter(|(formal, _)| !bound_before_receiver.contains_key(formal.as_str()))
        .map(|(formal, actual)| (*formal, *actual))
        .collect::<crate::symbol_resolver::GSigBinds>();
    // The receiver is applicable only as the instantiated declaration: `Column<U?>` admits a
    // caller's `Column<A>` (`A : Any`) structurally, but `U? = A` has no solution.
    // A variable of an enclosing postponed call is not yet a fixed type: the candidate applies
    // when some value of it makes the receiver fit, as for a top-level extension.
    let specialized = apply_inference_bindings(declared_receiver, &bindings);
    let fitted = crate::symbol_resolver::bind_receiver_type_variables(
        source,
        specialized,
        extension_receiver,
        deferred_type_variables,
    );
    if !crate::symbol_resolver::resolution_subtype(source, fitted, specialized) {
        return None;
    }
    let declared_params = generic.map_or(function.signature.params.as_slice(), |signature| {
        signature.params.as_slice()
    });
    let initial_params = declared_params
        .iter()
        .map(|parameter| crate::symbol_resolver::ty_subst(*parameter, &bindings))
        .collect::<Vec<_>>();
    let ContextualCallShape {
        params: _,
        call_sig,
        parameter_indices,
        context_sources,
        context_actual_types,
    } = contextual_call_shape_with(
        explicit_context_arguments,
        select_context_arguments,
        &initial_params,
        &full_call_sig,
        function.signature.context_count,
        arg_names,
    )
    .ok()?;
    // Context values are ordinary type-inference evidence. Their source is selected by the same
    // scope query as every contextual call, while their types constrain method formals here.
    for (parameter, actual) in context_actual_types.iter().enumerate() {
        let Some(actual) = actual else { continue };
        let declared = declared_params[parameter];
        intersection_inference::record_direct_lower_input(
            generic,
            declared,
            *actual,
            &mut lower_inputs,
        );
        unify_member_extension_slot(declared, *actual, deferred_type_variables, &mut bindings);
    }
    // Use the common index mapper over the SOURCE-VISIBLE shape. Implicit context parameters are
    // absent; explicitly named ones are present at the end and map back through
    // `parameter_indices` to their declaration slots.
    let argument_parameters = call_argument_parameter_indices(
        args.len(),
        parameter_indices.len(),
        arg_names,
        trailing_lambda,
        &call_sig,
    )?
    .into_iter()
    .enumerate()
    .map(|(source, parameter)| (parameter, source))
    .collect::<Vec<_>>();
    // Value arguments are lower and upper evidence for the method's formals, solved together by
    // the shared call-constraint solver, as for any other generic call: two lambdas returning
    // `List<Nothing>` and `List<T>` for one `(R) -> T` formal join at `List<T>`, rather than the
    // first argument fixing the formal for the second.
    let mut actuals = Vec::with_capacity(argument_parameters.len());
    for &(visible_parameter, source) in &argument_parameters {
        let Some(Some(actual)) = partial_arg_tys.get(source) else {
            continue;
        };
        let parameter = *parameter_indices.get(visible_parameter)?;
        let Some(&declared) = declared_params.get(parameter) else {
            continue;
        };
        let spread = is_spread_arg(source);
        // Generic signatures describe a vararg slot as its ARRAY (`Array<T>`), while call-site
        // inference is over its element. A spread contributes the source array's element and an
        // ordinary argument contributes its own type.
        if full_call_sig.vararg_index == Some(parameter) {
            intersection_inference::record_direct_lower_input(
                generic,
                declared.array_read_elem().unwrap_or(declared),
                if spread {
                    actual.array_read_elem().unwrap_or(*actual)
                } else {
                    *actual
                },
                &mut lower_inputs,
            );
        } else {
            intersection_inference::record_direct_lower_input(
                generic,
                declared,
                *actual,
                &mut lower_inputs,
            );
        }
        actuals.push((parameter, *actual, spread));
    }
    if let Some(generic) = generic {
        // The dispatch receiver's class arguments are fixed types here; only the method's own
        // formals are variables of this call.
        let applied = GenericSig {
            receiver: Some(apply_inference_bindings(
                declared_receiver,
                &shape.class_bindings,
            )),
            params: generic
                .params
                .iter()
                .map(|parameter| apply_inference_bindings(*parameter, &shape.class_bindings))
                .collect(),
            ..generic.clone()
        };
        let solved =
            crate::symbol_resolver::infer_generic_call_constraints_with_receiver_from_symbols(
                source,
                &applied,
                None,
                actuals,
                full_call_sig.vararg_index,
            );
        let mut inferred = solved.bindings.clone();
        // A formal the arguments bound only from above (`(T) -> Unit`) is not a lower bound to
        // join with the receiver's: it fills a formal nothing else solved and otherwise leaves it.
        for formal in &solved.upper_only {
            if !bindings.contains_key(formal.as_str()) {
                inferred
                    .entry(crate::types::TyParamName::new(formal))
                    .or_insert_with(|| solved.denotable_upper_binding(source, formal));
            }
        }
        // An active postponed call owns its variables; leave their constraints to that frame.
        inferred.retain(|formal, _| !deferred_type_variables.contains(formal));
        crate::symbol_resolver::merge_call_argument_bindings(
            source,
            &applied,
            explicit_type_args,
            &receiver_bindings,
            &mut bindings,
            inferred,
        );
    }
    // A formal observable only through another formal's bound (`T` of `E : EntityID<T>` on a
    // `Column<out E?>` receiver) is solved from that formal's applied bound, as for any other
    // generic call, before it can fall back to its own bound.
    if let Some(generic) = generic {
        crate::symbol_resolver::resolve_bound_violating_bindings(
            Some(source),
            generic,
            &mut bindings,
            explicit_type_args,
        );
        // A solved formal must satisfy its declared bounds, as for any other generic call:
        // `<T : Any, S : T, C : Column<S>> C.references(ref: Column<T>)` does not apply to a
        // `Column<Int>` receiver with an `EntityID<Int>` reference, since `S = Int` is not a `T`.
        // A relation through a formal that is still open (`C := Holder<R>` for `C : Sink<R>` in a
        // recursive call) stays open, as in ordinary generic call selection.
        if !crate::symbol_resolver::generic_bindings_admit_expected_return_intersection(
            generic,
            &bindings,
            None,
            |actual, bound| crate::symbol_resolver::resolution_subtype(source, actual, bound),
        ) {
            return None;
        }
    }
    // The expected result is an upper constraint: it fills a formal that the receiver, explicit
    // type arguments, arguments and their declared bounds left open, and raises a formal that
    // only lower bounds solved, but never contradicts their solution or decides applicability.
    // A contradiction is the call's result mismatch, not an inapplicable candidate. A formal it
    // fills can expose another through that formal's bound.
    let mut expected_only_formals = Vec::new();
    if let Some(expected) = result_constraint.expected() {
        let declared_ret = generic.map_or(function.signature.ret, |signature| signature.ret);
        let declared_ret = result_constraint.declaration_result(declared_ret);
        // A formal solved only from arguments in its own bare slots (`value: T`) has lower
        // bounds, not an equality: `Nothing` or `String` there still admits a `T` the expected
        // result asks for, provided each lower bound is its subtype. The receiver, explicit and
        // contextual bindings and every nested occurrence (`MutableList<T>`) stay equalities.
        let lower_bounded_only = |formal: &String| {
            !bound_before_receiver.contains_key(formal.as_str())
                && !crate::types::ty_mentions_param(declared_receiver, std::slice::from_ref(formal))
                && lower_inputs
                    .get(formal)
                    .is_some_and(|inputs| !inputs.is_empty())
                && !declared_params.iter().enumerate().any(|(index, declared)| {
                    let declared = if full_call_sig.vararg_index == Some(index) {
                        declared.array_read_elem().unwrap_or(*declared)
                    } else {
                        *declared
                    };
                    declared.non_null().ty_param_name().is_none()
                        && crate::types::ty_mentions_param(declared, std::slice::from_ref(formal))
                })
        };
        let mut from_expected = bindings.clone();
        from_expected.retain(|formal, _| !lower_bounded_only(&formal.to_string()));
        unify_member_extension_slot(
            declared_ret,
            expected,
            deferred_type_variables,
            &mut from_expected,
        );
        // A formal named by a solved formal's bound (`T` of `E : Entity<T>` once the receiver
        // fixed `E`) is determined by that relation even where it cannot be read yet, so the
        // expectation does not choose it.
        let determined_by_bound = |formal: &String| {
            generic.is_some_and(|generic| {
                generic
                    .formals
                    .iter()
                    .zip(&generic.formal_bounds)
                    .any(|(other, bounds)| {
                        other != formal
                            && bindings.contains_key(other.as_str())
                            && bounds.iter().any(|bound| {
                                crate::types::ty_mentions_param(
                                    *bound,
                                    std::slice::from_ref(formal),
                                )
                            })
                    })
            })
        };
        // Only this call's own formals are solved here; the caller's type parameters
        // (`U` of an enclosing `wrongTable<U>`) are fixed types, never variables of this call.
        let mut completed = bindings.clone();
        let mut refined = false;
        // The formals only the expectation solved: it bounds each from above, so a lambda that
        // produces one keeps its own result type.
        let mut solved_by_expected = Vec::new();
        for (formal, solution) in from_expected {
            let name = formal.to_string();
            let own_formal = generic.is_some_and(|generic| generic.formals.contains(&formal));
            if !own_formal || determined_by_bound(&name) {
                continue;
            }
            let admitted = match completed.get(&formal) {
                None => true,
                Some(&current) => {
                    current != solution
                        && lower_bounded_only(&name)
                        && lower_inputs[&name].iter().all(|lower| {
                            crate::symbol_resolver::resolution_subtype(source, *lower, solution)
                        })
                }
            };
            if admitted {
                if !completed.contains_key(&formal) {
                    solved_by_expected.push(formal);
                }
                completed.insert(formal, solution);
                refined = true;
            }
        }
        if let Some(generic) = generic.filter(|_| refined) {
            crate::symbol_resolver::resolve_bound_violating_bindings(
                Some(source),
                generic,
                &mut completed,
                explicit_type_args,
            );
            // An expectation the declared bounds reject (`Table<String>` for `Table<T>` when the
            // receiver's `E : Entity<T>` is `Entity<U>`) contributes nothing: the call keeps its
            // own solution and reports the result mismatch.
            if crate::symbol_resolver::generic_bindings_admit_expected_return_intersection(
                generic,
                &completed,
                None,
                |actual, bound| crate::symbol_resolver::resolution_subtype(source, actual, bound),
            ) {
                bindings = completed;
                expected_only_formals = solved_by_expected;
            }
        }
    }
    // The call's evidence so far, before any unsolved formal stands for its bound: a lambda
    // argument is shaped from THIS view, so a formal only a lambda can solve stays open for the
    // call's postponed-lambda analysis instead of being fixed to its bound ahead of that lambda.
    let open_formals = method_type_params
        .iter()
        .filter(|(_, formal)| !bindings.contains_key((*formal).as_str()))
        .map(|(_, formal)| *(*formal))
        .collect::<Vec<_>>();
    let visible_params_under = |bindings: &crate::symbol_resolver::GSigBinds| {
        let mut logical_params = declared_params
            .iter()
            .map(|parameter| apply_inference_bindings(*parameter, bindings))
            .collect::<Vec<_>>();
        // The selected-call handoff stores a vararg's logical ELEMENT because lowering packs
        // source expressions into the physical array. Candidate scoring, however, consumes the
        // declared ARRAY shape so it can distinguish an element from a spread array. Convert
        // exactly once at this semantic boundary regardless of whether the provider supplied
        // source syntax or metadata.
        if let Some(index) = full_call_sig.vararg_index {
            let parameter = logical_params.get_mut(index)?;
            *parameter = parameter.array_read_elem().unwrap_or(*parameter);
        }
        let visible_params = parameter_indices
            .iter()
            .map(|&parameter| logical_params[parameter])
            .collect::<Vec<_>>();
        Some((logical_params, visible_params))
    };
    let (_, open_visible_params) = visible_params_under(&bindings)?;
    for (index, parameter) in method_type_params {
        let fallback = generic
            .and_then(|signature| signature.formal_bounds.get(index))
            .and_then(|bounds| bounds.first())
            .copied()
            .map(|bound| crate::symbol_resolver::unsolved_formal_bound(bound, parameter, &bindings))
            .unwrap_or_else(|| Ty::obj("kotlin/Any"));
        bindings
            .entry(crate::types::TyParamName::new(parameter))
            .or_insert(fallback);
    }
    let (logical_params, visible_params) = visible_params_under(&bindings)?;
    let mut applicability_params = open_visible_params.clone();
    if let Some(index) = call_sig.vararg_index {
        let parameter = applicability_params.get_mut(index)?;
        *parameter = Ty::array(*parameter);
    }
    let mut applicability_arg_tys = partial_arg_tys.to_vec();
    for &(parameter, source) in &argument_parameters {
        let (Some(&expected), Some(Some(actual))) = (
            visible_params.get(parameter),
            applicability_arg_tys.get(source).copied(),
        ) else {
            continue;
        };
        if let Some(coerced) = unit_coerced_lambda(source, expected, actual) {
            applicability_arg_tys[source] = Some(coerced);
        }
    }
    let mut member = crate::libraries::LibraryMember::new(
        name.to_string(),
        applicability_params,
        function.signature.ret,
        String::new(),
    );
    member.call_sig = call_sig.clone();
    let applicability = score_candidate(
        &member.params,
        &member.call_sig,
        ArgSlots {
            args,
            partial_arg_tys: &applicability_arg_tys,
            arg_names,
            trailing_lambda,
        },
    )?;
    let score = applicability.rank;
    let result_preference = ResultPreference {
        unreachable_result: applicability.unreachable_result,
        discards_reference_result: applicability.discards_reference_result,
    };
    let ret = apply_inference_bindings(
        generic.map_or(function.signature.ret, |signature| signature.ret),
        &bindings,
    );
    // Ordinary extension and member calls publish these solutions on the call. A member
    // extension publishes them too, so an inlined `typeOf<T>()` receives the call-site argument.
    let type_arguments = generic
        .map(|signature| {
            signature
                .formals
                .iter()
                .map(|formal| {
                    member_extension_selection::solved_member_extension_type_argument(
                        &bindings, formal,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(InstantiatedMemberExtension {
        extension_receiver: apply_inference_bindings(declared_receiver, &bindings),
        logical_params,
        visible_params,
        open_visible_params,
        open_formals,
        expected_only_formals,
        context_sources,
        ret,
        call_sig,
        physical_vararg_index: full_call_sig.vararg_index,
        ranked: RankedMemberExtension {
            score,
            preference: result_preference,
            declaration: DeclarationShape {
                params: supplied_declaration_parameters(
                    declared_params,
                    &parameter_indices,
                    &argument_parameters,
                    full_call_sig.vararg_index,
                    &is_spread_arg,
                ),
                generic: generic.is_some(),
            },
        },
        argument_parameters,
        type_arguments,
        bindings,
        lower_inputs,
        parameter_indices,
    })
}

pub(super) struct InstantiatedMemberExtension {
    pub(super) extension_receiver: Ty,
    /// Full semantic parameter list: leading contexts followed by value parameters.
    pub(super) logical_params: Vec<Ty>,
    pub(super) visible_params: Vec<Ty>,
    /// The source-visible parameters under the call's evidence alone: a method formal no
    /// receiver, explicit type argument, typed argument, or expected result has solved is still
    /// itself here, where `visible_params` has its bound standing in for it.
    pub(super) open_visible_params: Vec<Ty>,
    /// The method formals that evidence leaves open in `open_visible_params`.
    pub(super) open_formals: Vec<crate::types::TyParamName>,
    /// The method formals only the call's expected result solved.
    pub(super) expected_only_formals: Vec<crate::types::TyParamName>,
    pub(super) context_sources: Vec<Option<ResolvedContextArgument>>,
    pub(super) ret: Ty,
    pub(super) call_sig: crate::libraries::CallSig,
    pub(super) physical_vararg_index: Option<usize>,
    pub(super) ranked: RankedMemberExtension,
    pub(super) argument_parameters: Vec<(usize, usize)>,
    /// Solved method type arguments in formal order. Published on the call when every formal
    /// has one, matching an ordinary extension call.
    pub(super) type_arguments: Vec<Option<Ty>>,
    /// Complete call-site solution retained until the selected candidate commits its arguments.
    pub(super) bindings: crate::symbol_resolver::GSigBinds,
    /// Declaration-owned lower constraints gathered from the receiver, contexts, and arguments.
    /// The selected candidate normalizes them into intersection facts at commitment time.
    pub(super) lower_inputs: HashMap<String, Vec<Ty>>,
    /// Maps the source-visible parameter order back to the normalized declaration parameters.
    pub(super) parameter_indices: Vec<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct MemberExtensionCall<'a> {
    pub(super) extension_receiver: Ty,
    pub(super) name: &'a str,
    pub(super) args: &'a [ExprId],
    pub(super) partial_arg_tys: &'a [Option<Ty>],
    pub(super) arg_names: Option<&'a [Option<String>]>,
    pub(super) explicit_type_args: &'a [Ty],
    pub(super) trailing_lambda: bool,
}

/// The facts about how a candidate's call result relates to its parameters that overload selection
/// prefers by, carried from the shared scorer so a member extension is chosen by the same rule as
/// any other callable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ResultPreference {
    /// A result-only producer argument whose class no input relates to its parameter's class.
    pub(super) unreachable_result: bool,
    /// A callable reference adapted to a `Unit` parameter that discards its own result.
    pub(super) discards_reference_result: bool,
}

impl ResultPreference {
    /// Narrows `candidates` by the shared result preferences, before receiver specificity, as
    /// applicability precedes specificity.
    pub(super) fn retain_preferred<T>(
        candidates: &mut Vec<T>,
        preference: impl Fn(&T) -> ResultPreference,
    ) {
        super::call_applicability::retain_result_preferred(
            candidates,
            |candidate| preference(candidate).unreachable_result,
            |candidate| preference(candidate).discards_reference_result,
        );
    }
}

/// The declaration side of a member extension's overload ranking: its declared parameters and
/// whether it has type variables of its own, as declaration specificity compares them.
#[derive(Clone, Debug)]
pub(super) struct DeclarationShape {
    pub(super) params: Box<[Ty]>,
    pub(super) generic: bool,
}

/// Everything overload selection ranks a member extension by.
#[derive(Clone, Debug)]
pub(super) struct RankedMemberExtension {
    pub(super) score: (usize, std::cmp::Reverse<usize>, bool),
    pub(super) preference: ResultPreference,
    pub(super) declaration: DeclarationShape,
}

/// The declared parameters the call's arguments map to, in argument order: a parameter the call
/// omits (a default) takes no part in specificity, and a vararg parameter stands for the element
/// its one argument supplies, unless that argument is a spread, which keeps the array shape.
fn supplied_declaration_parameters(
    declared_params: &[Ty],
    parameter_indices: &[usize],
    argument_parameters: &[(usize, usize)],
    vararg_index: Option<usize>,
    is_spread_arg: &dyn Fn(usize) -> bool,
) -> Box<[Ty]> {
    let mut mapped = argument_parameters.to_vec();
    mapped.sort_by_key(|&(_, source)| source);
    mapped
        .into_iter()
        .filter_map(|(visible_parameter, source)| {
            let parameter = *parameter_indices.get(visible_parameter)?;
            let declared = *declared_params.get(parameter)?;
            Some(
                if vararg_index == Some(parameter) && !is_spread_arg(source) {
                    declared.array_read_elem().unwrap_or(declared)
                } else {
                    declared
                },
            )
        })
        .collect()
}
