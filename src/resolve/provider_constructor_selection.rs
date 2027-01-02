//! Provider constructor selection through the common argument mapper and constraint solver.

use super::*;

pub(super) enum LibraryConstructorSelection {
    Selected,
    /// Reported; the call has the given type.
    Rejected(Ty),
    NoMatch(Option<std::sync::Arc<RejectedProviderConstructors>>),
    /// The selected constructor is not visible from the call site. Like kotlinc's invisible
    /// candidate it does not end the callable tower: the caller reports it only when no later
    /// level resolves the call.
    Invisible(Box<InvisibleConstructor>),
}

/// A selected constructor the call site cannot access, kept until its tower declines.
pub(super) struct InvisibleConstructor {
    pub(super) owner: TypeName,
    pub(super) classifier: crate::libraries::LibraryType,
    pub(super) member: crate::libraries::LibraryMember,
    pub(super) bindings: Option<crate::symbol_resolver::GSigBinds>,
}

/// Immutable evidence from one constructor selection attempt, in declaration order. Mapping
/// declines remain recorded but do not claim a type mismatch in candidate diagnostics.
pub(super) struct RejectedProviderConstructors {
    classifier: TypeName,
    generic: bool,
    candidates: Box<[CtorDelegationCandidate]>,
    rejected: Box<[ConstructorCandidateRejection]>,
}

impl RejectedProviderConstructors {
    fn new(
        classifier: TypeName,
        declaration: &crate::libraries::LibraryType,
        candidates: Vec<CtorDelegationCandidate>,
        rejected: Vec<ConstructorCandidateRejection>,
    ) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            classifier,
            generic: declaration.own_type_parameter_count != 0,
            candidates: candidates.into_boxed_slice(),
            rejected: rejected.into_boxed_slice(),
        })
    }

    pub(super) fn classifier(&self) -> TypeName {
        self.classifier
    }

    pub(super) fn generic(&self) -> bool {
        self.generic
    }

    pub(super) fn type_mismatches(
        &self,
    ) -> impl Iterator<Item = (&CtorDelegationCandidate, &ConstructorCandidateRejection)> {
        self.rejected.iter().filter_map(move |rejection| {
            if rejection.mapped_mismatches.is_empty() {
                return None;
            }
            let candidate = self
                .candidates
                .get(rejection.candidate_index)
                .expect("a rejected constructor index belongs to the selected candidate group");
            Some((candidate, rejection))
        })
    }
}

/// What a selection over a wider candidate family already decided for a constructor call.
#[derive(Clone, Copy)]
pub(super) enum ConstructorPreselection<'a> {
    /// Nothing: the constructor family is selected here.
    Open,
    /// One declaration was chosen; only it is materialized.
    Selected(&'a crate::libraries::FunctionInfo),
    /// The candidates are equally specific: report why, but commit none.
    Ambiguous,
    /// No candidate applies: commit none, whatever survives the filters here. The declaration
    /// the arguments map onto only records the type arguments it infers, and the rejection is
    /// left unreported for the shared selector's caller to report.
    Rejected,
}

impl Checker<'_> {
    /// The constructor path's view of one checked argument expression: its call-argument kind,
    /// with an integer literal typed by its semantic (not runtime) type.
    fn constructor_argument_kind(&self, scope: &CheckerScope<'_>, argument: ExprId) -> CallArgKind {
        self.constructor_argument_kind_with_actual(
            scope,
            argument,
            self.expr_types[argument.0 as usize],
        )
    }

    /// The inference input `kind` contributes to `declared`: an integer literal adapts to the
    /// first scalar bound along the declared type-parameter chain that can hold it, and callable
    /// references contribute their function shape to functional and SAM parameters.
    fn constructor_inference_input(&self, kind: &CallArgKind, declared: Ty) -> Ty {
        if matches!(kind, CallArgKind::FunctionValue { .. }) {
            return kind.inference_type(&self.fed_source(), declared);
        }
        let mut bounded = declared.non_null();
        while let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = bounded.kind() {
            let value_bound = self.integer_literal_semantic_type(bound);
            if kind.adapts_integer_literal_to(value_bound) {
                return value_bound;
            }
            bounded = bound.non_null();
        }
        kind.ty()
    }

    /// The type arguments that the enclosing declarations fix for `classifier`'s captured formals:
    /// the enclosing instance of an `inner` classifier, whether written or implicit, and the type
    /// parameters still visible around a classifier declared inside a generic declaration.
    fn enclosing_constructor_bindings(
        &self,
        scope: &CheckerScope<'_>,
        classifier: &crate::libraries::LibraryType,
        bound: Option<&crate::symbol_resolver::BoundInnerConstructorContext>,
    ) -> crate::symbol_resolver::GSigBinds {
        let captured = &classifier.type_params()[classifier.own_type_parameter_count..];
        if captured.is_empty() {
            return Default::default();
        }
        if let Some(context) = bound {
            return context.bindings().clone();
        }
        let source = self.fed_source();
        if let Some(context) =
            self.implicit_receiver_types(scope)
                .into_iter()
                .find_map(|receiver| {
                    crate::symbol_resolver::BoundInnerConstructorContext::new(
                        &source, receiver, classifier,
                    )
                })
        {
            return context.bindings().clone();
        }
        let visible = scope.visible_tparams();
        captured
            .iter()
            .filter_map(|captured| {
                visible
                    .binding_types()
                    .find(|binding| binding.ty_param_name() == Some(captured.as_str()))
                    .map(|binding| (crate::types::TyParamName::from(captured), binding))
            })
            .collect()
    }

    /// Select one provider constructor tier through the same argument mapper and specificity
    /// operation used by source primary/secondary constructors. Every provider declaration already
    /// owns its source call shape in `LibraryMember::call_sig`; no detached parameter inventory or
    /// origin-specific applicability logic participates in selection.
    pub(super) fn record_library_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        internal: TypeName,
        classifier: &crate::libraries::LibraryType,
        args: &[ExprId],
        options: LibraryConstructorOptions<'_>,
    ) -> Result<LibraryConstructorSelection, LibraryConstructorFailure> {
        let LibraryConstructorOptions {
            arg_names,
            applied_classifier,
            bound_outer,
            expected,
            priority,
            selected: preselection,
        } = options;
        let bound_context = match bound_outer {
            Some(receiver) => {
                let source = self.fed_source();
                let Some(context) = crate::symbol_resolver::BoundInnerConstructorContext::new(
                    &source, receiver, classifier,
                ) else {
                    return Ok(LibraryConstructorSelection::NoMatch(None));
                };
                Some(context)
            }
            None => None,
        };
        self.contextualize_constructor_arrays(scope, call, internal, args, arg_names);
        for &argument in args {
            if self.expr_types[argument.0 as usize] == Ty::Error
                && !self.file.is_callable_syntax(argument)
            {
                self.expr(scope, argument);
            }
        }
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let names = arg_names
            .map(<[Option<String>]>::to_vec)
            .unwrap_or_else(|| vec![None; args.len()]);
        let arguments = CtorDelegationCall::new(args.to_vec(), names, trailing_lambda);
        let applied_classifier = self.alias_constructor_fixed_application(call, applied_classifier);
        let explicit_type_arguments = applied_classifier
            .filter(|applied| {
                applied.kotlin_class_internal() == Some(internal)
                    && applied.type_args().len() == classifier.type_params().len()
            })
            .map(|applied| applied.type_args().to_vec())
            .unwrap_or_else(|| self.resolved_explicit_type_args(scope, call));
        let expected_classifier =
            Self::alias_constructor_result_constraint(applied_classifier, expected);
        struct CandidateBoundedContext {
            non_lambda_actuals: Vec<(usize, usize, Ty, bool)>,
            bounded_upper: crate::symbol_resolver::GSigBinds,
            call_sig: crate::libraries::CallSig,
        }

        let mut members = Vec::new();
        let mut member_bindings = Vec::new();
        let mut member_contexts: Vec<Option<CandidateBoundedContext>> = Vec::new();
        let mut candidates = Vec::new();
        let mut mapping_failures = Vec::new();
        let mut bound_failures = Vec::new();
        let mut type_argument_bound_failure = None;

        let mut declarations = self.constructor_declarations(internal, classifier);
        if let ConstructorPreselection::Selected(selected) = preselection {
            declarations.retain(|declaration| {
                declaration.stable_declaration == selected.stable_declaration
                    && declaration.descriptor == selected.callable.descriptor
            });
        }
        let low_priority_annotation =
            crate::types::type_name("kotlin/internal/LowPriorityInOverloadResolution");
        declarations.retain(|constructor| {
            let low = constructor.annotations.contains(&low_priority_annotation);
            match priority {
                ConstructorPriorityTier::All => true,
                ConstructorPriorityTier::Ordinary => !low,
                ConstructorPriorityTier::Low => low,
            }
        });
        for declaration in &mut declarations {
            if let Some(context) = &bound_context {
                let source = self.fed_source();
                let candidate = context
                    .candidate(
                        &source,
                        bound_outer.expect("a bound context has an enclosing receiver"),
                        internal,
                        classifier,
                        declaration.clone(),
                    )
                    .expect("a bound inner context has an inner constructor candidate");
                *declaration = candidate.member_with_return(candidate.semantic_signature().ret);
            }
            declaration.call_sig = Self::normalized_constructor_call_sig(declaration);
        }
        let partial = args
            .iter()
            .map(|&argument| {
                (!self.file.is_callable_syntax(argument))
                    .then(|| self.expr_types[argument.0 as usize])
            })
            .collect::<Vec<_>>();
        let declarations = self.eager_lambda_constructors(
            scope,
            eager_lambda_analysis::EagerLambdaCall {
                shape: UntypedLambdaCall {
                    args,
                    partial: &partial,
                    arg_names,
                    trailing_lambda,
                    type_args: &explicit_type_arguments,
                    expected,
                },
                label: call_implicit_lambda_label(self.file, call),
            },
            declarations,
        );

        for declaration in declarations {
            let mut member = declaration;
            if bound_context.is_none() {
                member.generic_sig =
                    crate::libraries::constructor_generic_signature(internal, classifier, &member);
            }
            let declaration_parameter_shapes = member.constructor_declaration_params().to_vec();
            let parameter_count = member.params.len();
            let call_sig = Self::normalized_constructor_call_sig(&member);
            let contextual = match self.contextual_call_shape_result(
                scope,
                &member.params,
                &call_sig,
                member.context_count,
                arg_names,
            ) {
                Ok(contextual) => contextual,
                Err(_) => continue,
            };
            let visible_slots = match call_argument_parameter_indices_result(
                args.len(),
                contextual.params.len(),
                arg_names,
                trailing_lambda,
                &contextual.call_sig,
            ) {
                Ok(slots) => slots,
                Err(failure) => {
                    mapping_failures.push((failure, (member.params.clone(), call_sig.clone())));
                    continue;
                }
            };
            let argument_slots = visible_slots
                .into_iter()
                .map(|slot| contextual.parameter_indices[slot])
                .collect::<Vec<_>>();
            let mut inferred = None;
            let mut candidate_context = None;
            if let Some(signature) = member
                .generic_sig
                .as_ref()
                .filter(|signature| signature.params.len() == parameter_count)
            {
                // A constructor takes no more type arguments than its class has type parameters. (A local
                // class's list also carries the enclosing parameters it captures, so a shorter list is
                // not judged here.)
                if applied_classifier.is_none()
                    && !explicit_type_arguments.is_empty()
                    && explicit_type_arguments.len() > signature.formals.len()
                {
                    self.report_call_type_argument_count(
                        call,
                        signature.formals.len(),
                        &Self::generic_constructor_display(signature, &member),
                    );
                    return Ok(LibraryConstructorSelection::Rejected(Ty::Error));
                }
                // Explicit type arguments are fixed before any argument is inferred: one outside
                // its bound rejects the constructor whatever its arguments are (`Box<String>("")`).
                if let Some(failure) = self.explicit_constructor_bound_violation(
                    &signature.formals,
                    signature,
                    &explicit_type_arguments,
                ) {
                    type_argument_bound_failure.get_or_insert_with(|| {
                        (
                            failure,
                            Self::generic_constructor_display(signature, &member),
                            bound_context.as_ref().map(|context| {
                                library_constructor_failure::BoundConstructorDiagnostic::new(
                                    context.outer(),
                                    signature.clone(),
                                )
                            }),
                            self.rejected_constructor_function_arguments(
                                args,
                                &argument_slots,
                                signature,
                                &explicit_type_arguments,
                            ),
                        )
                    });
                    continue;
                }
                let expected_arguments = expected_classifier
                    .map(Ty::non_null)
                    .filter(|expected| expected.obj_internal() == Some(internal))
                    .map(Ty::type_args)
                    .unwrap_or_default();
                let dnn_null_formal = args
                    .iter()
                    .copied()
                    .zip(argument_slots.iter().copied())
                    .find_map(|(argument, parameter)| {
                        if !Self::null_only_type(self.expr_types[argument.0 as usize]) {
                            return None;
                        }
                        Self::dnn_inference_formal_for_parameter(
                            signature,
                            parameter,
                            |formal_index| {
                                explicit_type_arguments
                                    .get(formal_index)
                                    .or_else(|| expected_arguments.get(formal_index))
                                    .is_some_and(|argument| {
                                        !argument.mentions_error()
                                            && !argument.mentions_pending()
                                            && !argument.is_star_projection()
                                    })
                            },
                        )
                    });
                if let Some(formal) = dnn_null_formal {
                    self.diags.report_error(
                        self.call_callee_name_span(call),
                        crate::diagnostic_wording::cannot_infer_parameter_type(&formal),
                    );
                    return Ok(LibraryConstructorSelection::Rejected(Ty::Error));
                }
                let explicit_bindings =
                    crate::symbol_resolver::seeded_gsig_binds(signature, &explicit_type_arguments);
                let mut enclosing_context_formals = crate::fx_hash::HashSet::default();
                let mut postponed_inputs = Vec::new();
                // Formals a postponed lambda or callable reference still has to constrain: its
                // result is evidence a producer's result cannot pre-empt.
                let mut deferred_lambda_formals = crate::fx_hash::HashSet::default();
                let mut actuals = Vec::with_capacity(args.len());
                for (source, (&argument, &parameter)) in
                    args.iter().zip(&argument_slots).enumerate()
                {
                    let is_lambda = matches!(self.file.expr(argument), Expr::Lambda { .. });
                    let is_callable_ref =
                        matches!(self.file.expr(argument), Expr::CallableRef { .. });
                    let symbolic = signature.params[parameter];
                    let whole_array = self.file.is_spread_arg(argument)
                        || (call_sig.vararg_index == Some(parameter)
                            && arg_names
                                .and_then(|names| names.get(source))
                                .is_some_and(Option::is_some));
                    let checked_lambda = is_lambda
                        && self.lambda_parameters_are_contextual(argument)
                        && !self.expr_types[argument.0 as usize].mentions_error()
                        && !self.expr_types[argument.0 as usize].mentions_pending();
                    let element = if call_sig.vararg_index == Some(parameter) && !whole_array {
                        symbolic.array_read_elem().unwrap_or(symbolic)
                    } else {
                        symbolic
                    };
                    let unshaped_lambda = is_lambda
                        && !checked_lambda
                        && !self.is_call_argument(call)
                        && matches!(
                            element.non_null().kind(),
                            TyKind::TyParam(..) | TyKind::Var(..)
                        )
                        && super::lambda_call_shapes::unfixed_parameter(
                            element,
                            &explicit_bindings,
                        )
                        .is_some_and(|element| {
                            self.lambda_awaits_unshaped_analysis(argument, element)
                        });
                    // A lambda that writes every parameter type has its function shape in its
                    // own syntax: `Pair(1, { it: Int -> it.toString() })` is `(Int) -> String`
                    // evidence for the constructor's variables, as it is for a function call.
                    let explicit_lambda = self.lambda_syntax_fixes_function_shape(
                        argument,
                        self.functional_parameter_shape(element),
                    );
                    if unshaped_lambda || explicit_lambda {
                        let natural = self.check_unshaped_argument(
                            scope,
                            argument,
                            call_implicit_lambda_label(self.file, call),
                        );
                        actuals.push((source, parameter, natural, whole_array));
                        continue;
                    }
                    if is_lambda && !checked_lambda {
                        for formal in &signature.formals {
                            if ty_mentions_param(symbolic, std::slice::from_ref(formal)) {
                                deferred_lambda_formals.insert(*formal);
                            }
                        }
                        continue;
                    }
                    let mut declared = symbolic;
                    if call_sig.vararg_index == Some(parameter) && !whole_array {
                        declared = declared.array_read_elem().unwrap_or(declared);
                    }
                    if is_callable_ref {
                        let current = self.expr_types[argument.0 as usize];
                        if current == Ty::Error
                            || self
                                .expression_function_type(scope, argument, current)
                                .is_none()
                        {
                            let open_formals = signature
                                .formals
                                .iter()
                                .filter(|formal| {
                                    !explicit_bindings.contains_key((*formal).as_str())
                                })
                                .cloned()
                                .collect::<Vec<_>>();
                            let expected = crate::types::ty_subst_keep_unbound_closed(
                                declared,
                                &explicit_bindings,
                            );
                            if let Some(expected_callable) = self
                                .functional_parameter_shape(expected)
                                .filter(|ty| ty.is_fun())
                            {
                                self.probe_postponed_callable_reference(
                                    scope,
                                    call,
                                    argument,
                                    &open_formals,
                                    expected_callable,
                                );
                            }
                        }
                    }
                    let kind = self.constructor_argument_kind(scope, argument);
                    if is_callable_ref && kind.ty() == Ty::Error {
                        continue;
                    }
                    let has_postponed_input = self.call_result_has_postponed_input_formal(argument);
                    let unbound_result = self.unbound_contextual_result_signature(argument);
                    if has_postponed_input || unbound_result.is_some() {
                        let mut carries_enclosing_context = false;
                        for formal in &signature.formals {
                            if ty_mentions_param(declared, std::slice::from_ref(formal)) {
                                if has_postponed_input
                                    || unbound_result.as_ref().is_some_and(|nested| {
                                        Self::producer_result_incorporates_formal_bound(
                                            nested,
                                            nested.ret,
                                            declared,
                                            *formal,
                                            &signature.formals,
                                        )
                                    })
                                {
                                    enclosing_context_formals.insert(*formal);
                                }
                                carries_enclosing_context = true;
                            }
                        }
                        if carries_enclosing_context {
                            postponed_inputs.push((argument, parameter, whole_array));
                            continue;
                        }
                    }
                    let actual = self.constructor_inference_input(&kind, declared);
                    actuals.push((source, parameter, actual, whole_array));
                }
                // The call infers its own `T`, distinct from the class's `T` when that is in
                // scope as a fixed type (inside the class or an inner class).
                let source = self.fed_source();
                let inference_actuals = actuals
                    .iter()
                    .flat_map(|&(source_argument, parameter, actual, whole_array)| {
                        // `actual` has already applied source argument semantics such as
                        // integer-literal adaptation to a final scalar bound. A conditional's
                        // branches get the same view one by one, so re-reading their nominal
                        // expression slots cannot undo that decision (`R<T: Long>(if (c) 0 else 1)`).
                        let inputs = match conditional_branch::conditional_argument_branches(
                            self.file,
                            args[source_argument],
                        ) {
                            Some(branches) if !whole_array => {
                                let mut declared = signature.params[parameter];
                                if call_sig.vararg_index == Some(parameter) {
                                    declared = declared.array_read_elem().unwrap_or(declared);
                                }
                                branches
                                    .into_iter()
                                    .map(|branch| {
                                        self.constructor_inference_input(
                                            &self.constructor_argument_kind(scope, branch),
                                            declared,
                                        )
                                    })
                                    .collect()
                            }
                            _ => vec![actual],
                        };
                        inputs
                            .into_iter()
                            .map(move |input| (source_argument, parameter, input, whole_array))
                    })
                    .collect::<Vec<_>>();
                let constraints = crate::symbol_resolver::CallSiteVariables::solve(
                    signature,
                    self.call_site(call),
                    |signature| {
                        crate::symbol_resolver::infer_generic_call_constraints_with_argument_ordinals(
                            &source,
                            signature,
                            inference_actuals,
                            call_sig.vararg_index,
                        )
                    },
                );
                let owner = super::type_parameter_owners::classifier_type_parameter_owner(
                    &source, internal, classifier,
                );
                if let Some(contradictions) =
                    super::generic_argument_bounds::ArgumentContradictions::new(
                        signature,
                        &constraints.bound_violations,
                        owner,
                        |source_argument| {
                            let argument = *args.get(source_argument)?;
                            let parameter = *argument_slots.get(source_argument)?;
                            Some((argument, *signature.params.get(parameter)?))
                        },
                    )
                {
                    bound_failures.push(LibraryConstructorFailure::ArgumentContradictions(
                        Box::new(contradictions),
                    ));
                    continue;
                }
                let tightest_upper = constraints.tightest_upper_bindings(&source);
                // Captured formals are evidence before the expected result seeds the
                // constructor's own formals: a supertype need not name them, and the seed commits
                // only a complete application.
                let mut fixed = constraints.bindings.clone();
                fixed.extend(self.enclosing_constructor_bindings(
                    scope,
                    classifier,
                    bound_context.as_ref(),
                ));
                let mut bindings = constructor_commitment::initial_provider_bindings(
                    &source,
                    internal,
                    classifier,
                    expected_classifier,
                    &fixed,
                    &constraints.upper_only,
                    &tightest_upper,
                );
                if let Some(expected) = expected_classifier {
                    if let Some(expected_bindings) =
                        crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                            &source,
                            signature,
                            expected,
                            |actual, bound| self.receiver_is_assignable(actual, bound),
                        )
                    {
                        self.retain_expected_flexible_constructor_bindings(
                            constructor_commitment::ExpectedConstructorBindingInputs {
                                source: &source,
                                signature,
                                expected,
                                expected_bindings: &expected_bindings,
                                nullable_flexible_roots: &constraints.nullable_flexible_roots,
                                explicit_type_arguments: &explicit_type_arguments,
                                actuals: &actuals,
                                vararg_index: call_sig.vararg_index,
                            },
                            &mut bindings,
                        );
                        // An invariant occurrence of a class variable in the constructed result is an
                        // equality constraint from the expected type, the same rule an ordinary
                        // generic call applies. Argument evidence is only a bound on the variable
                        // (a `Strategy<in K>` argument bounds `K` from above), so the equality
                        // replaces it once the complete parameter substitution admits every
                        // argument and the declared bounds. An ordinary `Int` value still cannot
                        // masquerade as an arbitrary lexical `T`: it does not fit `T`.
                        let invariant = crate::symbol_resolver::expected_result_equality_formals(
                            &source,
                            signature,
                            expected,
                            &expected_bindings,
                        );
                        for formal in invariant {
                            let Some(index) = signature
                                .formals
                                .iter()
                                .position(|candidate| candidate == formal)
                            else {
                                continue;
                            };
                            if explicit_type_arguments
                                .get(index)
                                .is_some_and(|argument| *argument != Ty::Error)
                            {
                                continue;
                            }
                            let Some(&fixed) = expected_bindings.get(formal.as_str()) else {
                                continue;
                            };
                            if bindings.get(formal.as_str()).copied() == Some(fixed) {
                                continue;
                            }
                            let mut contributed = false;
                            crate::symbol_resolver::commit_expected_result_equality(
                                signature,
                                &mut bindings,
                                crate::types::TyParamName::new(&formal),
                                fixed,
                                |actual, bound| self.generic_bound_admits(actual, bound),
                                |trial| {
                                    let fits = actuals.iter().all(
                                        |&(source_argument, parameter_index, _, whole_array)| {
                                            let symbolic = signature.params[parameter_index];
                                            if !ty_mentions_param(
                                                symbolic,
                                                std::slice::from_ref(&formal),
                                            ) {
                                                return true;
                                            }
                                            contributed = true;
                                            let mut parameter =
                                                crate::symbol_resolver::ty_subst_keep_unbound(
                                                    symbolic, trial,
                                                );
                                            if call_sig.vararg_index == Some(parameter_index)
                                                && !whole_array
                                            {
                                                parameter = parameter
                                                    .array_read_elem()
                                                    .unwrap_or(parameter);
                                            }
                                            let expression = args[source_argument];
                                            self.argument_fits_equality_substitution(
                                                scope,
                                                expression,
                                                self.expr_types[expression.0 as usize],
                                                parameter,
                                            )
                                        },
                                    );
                                    contributed && fits
                                },
                            );
                        }
                        // An invariant constructor result is an equality constraint on its class
                        // variables, but only when every argument still fits after applying that
                        // equality. This is the same bidirectional rule used for ordinary generic
                        // calls: `Box(Concrete)` may become `Box<Base>` in a `Box<Base>` context,
                        // while `Bag(listOf(Other()))` must remain `Bag<Other>` when `List` is
                        // invariant and therefore fail against `Bag<Entry>` at the value boundary.
                        crate::symbol_resolver::widen_invariant_expected_bindings(
                            &source,
                            signature,
                            explicit_type_arguments.as_slice(),
                            &crate::symbol_resolver::GSigBinds::default(),
                            &mut bindings,
                            crate::symbol_resolver::ExpectedResult::new(
                                &expected_bindings,
                                expected,
                                &constraints.invariantly_fixed,
                            ),
                            |actual, bound| self.receiver_is_assignable(actual, bound),
                        );
                        crate::symbol_resolver::apply_expected_result_upper_bounds(
                            &signature.formals,
                            |index| {
                                explicit_type_arguments.get(index).is_some_and(|arg| {
                                    !arg.mentions_error() && !arg.mentions_pending()
                                })
                            },
                            &mut bindings,
                            &expected_bindings,
                            |actual, bound| self.receiver_is_assignable(actual, bound),
                        );
                    }
                }
                // A postponed producer's result constrains the constructor's open variables
                // exactly as it does for a function call: the same round solves it against the
                // parameter's expectation and joins lower bounds into a common supertype.
                let postponed_producers = postponed_inputs
                    .iter()
                    .map(|&(argument, parameter, whole_array)| {
                        super::postponed_producer_round::PostponedProducerInput {
                            argument,
                            parameter,
                            whole_array,
                        }
                    })
                    .collect::<Vec<_>>();
                let before_producers = bindings.clone();
                self.apply_postponed_producers(
                    &super::postponed_producer_round::PostponedProducerContext {
                        call,
                        signature,
                        type_args: &explicit_type_arguments,
                        receiver_bindings: &crate::symbol_resolver::GSigBinds::default(),
                        expected_result_bindings: None,
                        vararg_index: call_sig.vararg_index,
                    },
                    &postponed_producers,
                    &mut bindings,
                );
                // A producer's result must not fix a variable a postponed lambda still has to
                // constrain; that variable completes after the lambda is analysed.
                for formal in &deferred_lambda_formals {
                    if !before_producers.contains_key(formal.as_str()) {
                        bindings.remove(formal.as_str());
                    }
                }
                // Without independent evidence, a constructor variable that supplies context to a
                // postponed producer completes from its declared upper bound. Substitute preceding
                // solutions so dependent bounds (`U : Base<T>`) retain their semantic application.
                for (index, formal) in classifier.type_params().iter().enumerate() {
                    if !enclosing_context_formals.contains(&crate::types::TyParamName::new(formal))
                        || bindings
                            .get(formal.as_str())
                            .is_some_and(|binding| *binding != Ty::Error)
                    {
                        continue;
                    }
                    let known = classifier
                        .type_params()
                        .iter()
                        .take(index)
                        .filter_map(|known_formal| {
                            bindings
                                .get(known_formal.as_str())
                                .copied()
                                .filter(|binding| *binding != Ty::Error)
                                .map(|binding| (known_formal.clone(), binding))
                        })
                        .collect::<HashMap<_, _>>();
                    if let Some(bound) = classifier
                        .type_param_bounds()
                        .get(index)
                        .and_then(|bounds| bounds.first())
                        .copied()
                        .filter(|bound| *bound != Ty::Error)
                    {
                        bindings.insert(
                            crate::types::TyParamName::new(formal),
                            crate::symbol_resolver::ty_subst_keep_unbound(bound, &known),
                        );
                    }
                }
                crate::trace_compiler!(
                    "expected_call",
                    "provider constructor={} expected={expected_classifier:?} generic_params={:?} actuals={actuals:?} upper_only={:?} upper_bounds={:?} bindings={bindings:?}",
                    internal.render(),
                    signature.params,
                    constraints.upper_only,
                    constraints.upper_bounds,
                );
                // Constructor type arguments belong to the classifier. They are fixed before
                // ordinary argument constraints participate (`Foo<String>(42.0)` cannot infer the
                // primary constructor's `T` as `Double`). Kotlin constructors introduce no
                // independent function type parameters, so the classifier's declaration-order
                // formal prefix is the exact binding target. An underscore remains unbound and is
                // completed by the argument/expected-type constraints above.
                for (formal, explicit) in classifier
                    .type_params
                    .iter()
                    .zip(explicit_type_arguments.iter().copied())
                {
                    if !explicit.mentions_error() && !explicit.mentions_pending() {
                        bindings.insert(crate::types::TyParamName::new(formal), explicit);
                    }
                }
                // Expected-result inference runs after argument inference and may replace a class
                // binding (`C<T : Bound>` expected as `I<Unrelated>` through `C<T> : I<T>`).
                // Revalidate the completed classifier bindings here; validating only the earlier
                // argument constraints lets an impossible expected type construct C<Unrelated>.
                // A formal that only another formal's bound mentions (`D : Data<E>`) is solved by
                // reading the applied supertype of the formal's binding, as for a call.
                crate::symbol_resolver::resolve_bound_violating_bindings(
                    Some(&source),
                    signature,
                    &mut bindings,
                    explicit_type_arguments.as_slice(),
                );
                let violated_bound = crate::symbol_resolver::generic_binding_bound_violation(
                    signature,
                    &bindings,
                    |actual, bound| self.generic_bound_admits(actual, bound),
                );
                if let Some(failure) = violated_bound {
                    type_argument_bound_failure.get_or_insert_with(|| {
                        (
                            failure,
                            Self::generic_constructor_display(signature, &member),
                            bound_context.as_ref().map(|context| {
                                library_constructor_failure::BoundConstructorDiagnostic::new(
                                    context.outer(),
                                    signature.clone(),
                                )
                            }),
                            Vec::new(),
                        )
                    });
                    continue;
                }
                let bounded_upper =
                    constructor_commitment::bounded_provider_constructor_upper_bounds(
                        &source,
                        signature,
                        expected_classifier,
                        &explicit_bindings,
                        &constraints.bindings,
                        &constraints.upper_only,
                        &mut bindings,
                    );
                let result_arguments =
                    crate::symbol_resolver::completed_constructor_result_arguments(
                        internal,
                        classifier.type_params(),
                        classifier.type_param_bounds(),
                        &bindings,
                    );
                // A Java constructor declares its parameters with flexible occurrences of the
                // class variables, so a variable an argument solved is flexible in the
                // constructed type: `Box(value)` is a `Box<String!>`. A written type argument
                // is taken as written. A JDK constructor the builtins declare in Kotlin
                // (`AtomicReference<T>(value: T)`) has no flexible occurrence.
                let result_arguments = if classifier.is_kotlin {
                    result_arguments
                } else {
                    let solved_by_argument = |formal: &String| {
                        actuals.iter().any(|&(_, parameter, _, _)| {
                            mentions_flexibly(signature.params[parameter], formal)
                        })
                    };
                    result_arguments
                        .into_iter()
                        .zip(classifier.type_params())
                        .enumerate()
                        .map(|(index, (argument, formal))| {
                            let written = explicit_type_arguments
                                .get(index)
                                .is_some_and(|written| *written != Ty::Error);
                            if written || argument.is_nullable() || !solved_by_argument(formal) {
                                argument
                            } else {
                                Ty::platform_nullable(argument)
                            }
                        })
                        .collect()
                };
                member.ret = Ty::obj_args_name(internal, &result_arguments);
                member.params = signature
                    .params
                    .iter()
                    .map(|parameter| {
                        crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &bindings)
                    })
                    .collect();
                inferred = Some(bindings);
                if !bounded_upper.is_empty() {
                    candidate_context = Some(CandidateBoundedContext {
                        non_lambda_actuals: actuals,
                        bounded_upper,
                        call_sig: call_sig.clone(),
                    });
                }
            }
            member.call_sig = call_sig;
            candidates.push(CtorDelegationCandidate {
                visible: self.constructor_visible(
                    internal,
                    member.visibility,
                    member.external_identity,
                ),
                target: ResolvedCtorDelegationTarget::Super {
                    owner: internal,
                    params: member.params.clone(),
                    declaration_params: declaration_parameter_shapes.clone(),
                    implicit_outer: None,
                    stable_declaration: member.stable_declaration,
                    external_identity: member.external_identity,
                },
                context_count: member.context_count,
                param_names: member.call_sig.param_names.to_vec(),
                defaults: member.call_sig.param_defaults.to_vec(),
                vararg: member.call_sig.vararg_index,
                supports_default_abi: member.default_realization.is_some(),
                low_priority: member.annotations.contains(&crate::types::type_name(
                    "kotlin/internal/LowPriorityInOverloadResolution",
                )),
                parameter_constraints: declaration_parameter_shapes
                    .iter()
                    .copied()
                    .map(Self::constructor_shape_constraint)
                    .collect(),
                implicit_integer_coercion: member.call_sig.implicit_integer_coercion.to_vec(),
                lambda_receivers: if member.call_sig.lambda_receiver_params.len() == parameter_count
                {
                    member.call_sig.lambda_receiver_params.to_vec()
                } else {
                    Self::semantic_lambda_receiver_flags(&member.params)
                },
            });
            members.push(member);
            member_bindings.push(inferred);
            member_contexts.push(candidate_context);
        }

        let (candidate_index, mut selected) =
            match self.select_source_constructor(scope, &arguments, &candidates, false) {
                SourceConstructorSelection::Selected {
                    candidate_index,
                    resolved,
                } => (candidate_index, *resolved),
                SourceConstructorSelection::NoMatch { mismatch, rejected } => {
                    if let Some(mismatch) = mismatch {
                        let rejections = RejectedProviderConstructors::new(
                            internal, classifier, candidates, rejected,
                        );
                        return Err(LibraryConstructorFailure::TypeMismatch {
                            source_argument: mismatch.source_argument,
                            expected: mismatch.expected,
                            actual: mismatch.actual,
                            result: members.first().map(|member| member.ret),
                            rejections,
                        });
                    }
                    if candidates.is_empty() {
                        if mapping_failures.is_empty() {
                            if let Some(failure) =
                                bound_failures
                                    .into_iter()
                                    .min_by_key(|failure| match failure {
                                        LibraryConstructorFailure::TypeMismatch {
                                            source_argument,
                                            ..
                                        } => *source_argument,
                                        LibraryConstructorFailure::ArgumentContradictions(
                                            contradictions,
                                        ) => contradictions.first_argument(),
                                        LibraryConstructorFailure::Mapping(_)
                                        | LibraryConstructorFailure::TypeArgumentMismatch {
                                            ..
                                        } => usize::MAX,
                                    })
                            {
                                return Err(failure);
                            }
                        }
                        if let Some((
                            (expected, actual),
                            constructor,
                            bound_constructor,
                            postponed_arguments,
                        )) = type_argument_bound_failure
                        {
                            return Err(LibraryConstructorFailure::TypeArgumentMismatch {
                                expected,
                                actual,
                                classifier: internal,
                                explicit: explicit_type_arguments,
                                constructor,
                                bound_constructor,
                                postponed_arguments,
                            });
                        }
                        if let Some((failure, (params, call_sig))) =
                            take_unanimous_mapping_error(&mut mapping_failures)
                        {
                            return Err(LibraryConstructorFailure::mapping(
                                failure,
                                params,
                                call_sig,
                                internal.nested_segment_ref().to_string(),
                            ));
                        }
                    }
                    let rejections = (!rejected.is_empty()).then(|| {
                        RejectedProviderConstructors::new(
                            internal, classifier, candidates, rejected,
                        )
                    });
                    return Ok(LibraryConstructorSelection::NoMatch(rejections));
                }
                SourceConstructorSelection::Ambiguous { .. } => {
                    return Ok(LibraryConstructorSelection::NoMatch(None));
                }
            };
        match preselection {
            ConstructorPreselection::Ambiguous => {
                return Ok(LibraryConstructorSelection::NoMatch(None))
            }
            ConstructorPreselection::Rejected => {
                // The type arguments this declaration infers type the call; its caller reports
                // the rejection.
                if let Some(Some(bindings)) = member_bindings.get(candidate_index) {
                    self.record_library_constructor_type_arguments(
                        call, internal, classifier, bindings,
                    );
                }
                return Ok(LibraryConstructorSelection::Rejected(Ty::Error));
            }
            ConstructorPreselection::Open | ConstructorPreselection::Selected(_) => {}
        }
        let Some(mut member) = members.get(candidate_index).cloned() else {
            return Ok(LibraryConstructorSelection::NoMatch(None));
        };
        let mut selected_bindings = member_bindings[candidate_index].clone();
        if let (
            Some(ref mut bindings),
            Some(CandidateBoundedContext {
                non_lambda_actuals,
                bounded_upper,
                call_sig: candidate_call_sig,
            }),
            Some(signature),
        ) = (
            &mut selected_bindings,
            member_contexts
                .get_mut(candidate_index)
                .and_then(Option::take),
            member.generic_sig.clone(),
        ) {
            self.resolve_bounded_provider_constructor_lambdas(
                scope,
                &mut member,
                bindings,
                &mut selected,
                constructor_commitment::BoundedProviderConstructorContext {
                    call,
                    internal,
                    classifier,
                    signature: &signature,
                    call_sig: &candidate_call_sig,
                    args,
                    explicit_type_arguments: &explicit_type_arguments,
                    non_lambda_actuals: &non_lambda_actuals,
                    bounded_upper,
                },
            );
        }
        let annotation = if classifier.is_annotation() {
            let Some(construction) = dependency_annotation_defaults::dependency_construction(
                self.libraries,
                classifier,
                &member,
            ) else {
                return Ok(LibraryConstructorSelection::NoMatch(None));
            };
            Some(construction)
        } else {
            None
        };
        let bindings = &selected_bindings;
        // A constructor is as invisible as its classifier: the candidate yields to every later
        // tower level either way, as kotlinc's does.
        if !self.constructor_accessible(internal, &member) || self.classifier_hidden(internal) {
            return Ok(LibraryConstructorSelection::Invisible(Box::new(
                InvisibleConstructor {
                    owner: internal,
                    classifier: classifier.clone(),
                    member,
                    bindings: bindings.clone(),
                },
            )));
        }
        let target = if (!selected.omitted.is_empty()
            || (member.descriptor.is_empty() && member.default_realization.is_some()))
            && member.default_realization.is_some()
        {
            let realization = member
                .default_realization
                .as_deref()
                .expect("checked above");
            ResolvedConstructor::Synthetic {
                owner: internal,
                outer: None,
                ctor: crate::symbol_resolver::SyntheticCtorCall {
                    declaration: member.clone(),
                    descriptor: realization.descriptor.clone(),
                    real_params: realization.real_params.clone(),
                    mask_count: realization.mask_count,
                },
                annotation,
                context_args: selected.context_args.clone(),
                argument_slots: selected.argument_slots.clone(),
                omitted: selected.omitted.clone(),
                args: args.to_vec(),
            }
        } else if selected.argument_slots == (0..args.len()).collect::<Vec<_>>()
            && selected.omitted.is_empty()
            // The positional form reads every argument from a vararg's slot on as one of its
            // elements, so a parameter after the vararg (`C("t", *keys, exclude = x)`) needs its
            // selected slot.
            && member
                .call_sig
                .vararg_index
                .is_none_or(|vararg| vararg + 1 == member.params.len())
        {
            ResolvedConstructor::Plain {
                owner: internal,
                outer: None,
                member: member.clone(),
                annotation,
                context_args: selected.context_args.clone(),
                args: args.to_vec(),
            }
        } else {
            ResolvedConstructor::PlainSlots {
                owner: internal,
                outer: None,
                member: member.clone(),
                annotation,
                context_args: selected.context_args.clone(),
                argument_slots: selected.argument_slots.clone(),
                omitted: selected.omitted.clone(),
            }
        };
        self.recheck_selected_constructor_callable_references(
            scope,
            args,
            &selected.argument_types,
        );
        if !self.expect_selected_constructor_args(
            scope,
            call,
            args,
            arg_names,
            &target,
            bindings.as_ref(),
        ) {
            return Ok(LibraryConstructorSelection::NoMatch(None));
        }
        if let Expr::Call { callee, .. } = self.file.expr(call) {
            self.reject_inaccessible_classifier_expression(*callee, internal);
        }
        self.check_selected_constructor_lambdas(scope, args, &selected.argument_types);
        let publication =
            constructor_commitment::ConstructorDeclarationShape::provider(classifier, &member);
        self.commit_constructor(scope, call, target.clone(), publication);
        if let Some(Some(bindings)) = member_bindings.get(candidate_index) {
            self.record_library_constructor_type_arguments(call, internal, classifier, bindings);
        }
        Ok(LibraryConstructorSelection::Selected)
    }

    /// Check the arguments of a selected constructor against its specialized parameters, passing
    /// open call-site variables so uninferred nested generic calls wait instead of capturing an
    /// unsolved constructor formal.
    fn expect_selected_constructor_args(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        arg_names: Option<&[Option<String>]>,
        target: &ResolvedConstructor,
        bindings: Option<&crate::symbol_resolver::GSigBinds>,
    ) -> bool {
        let member = match target {
            ResolvedConstructor::Plain { member, .. }
            | ResolvedConstructor::PlainSlots { member, .. } => member,
            ResolvedConstructor::Synthetic { ctor, .. } => &ctor.declaration,
            ResolvedConstructor::Source { .. } => return true,
        };
        let arg_tys = args
            .iter()
            .map(|argument| self.expr_types[argument.0 as usize])
            .collect::<Vec<_>>();
        let Some(contextual) = self.contextual_call_shape(
            scope,
            &member.params,
            &member.call_sig,
            member.context_count,
            arg_names,
        ) else {
            return false;
        };
        let declared = member
            .generic_sig
            .as_ref()
            .map(|signature| &signature.params[..]);
        let declared = declared.filter(|declared| declared.len() == member.params.len());
        let call_site_params =
            bindings
                .zip(member.generic_sig.as_ref())
                .map(|(bindings, signature)| {
                    let open_formals: Vec<crate::types::TyParamName> = signature
                        .formals
                        .iter()
                        .copied()
                        .filter(|formal| {
                            !bindings
                                .get(formal.as_str())
                                .is_some_and(|binding| *binding != Ty::Error)
                        })
                        .collect();
                    let variables = crate::symbol_resolver::CallSiteVariableMap::for_call(
                        &open_formals,
                        self.call_site(call),
                    );
                    member
                        .params
                        .iter()
                        .map(|&parameter| variables.instantiate_type(parameter))
                        .collect::<Vec<_>>()
                });
        let site_params = call_site_params
            .as_deref()
            .and_then(|params| contextual.call_site_params(params));
        self.expect_selected_call_args(
            scope,
            CallArgs {
                call,
                args,
                arg_tys: &arg_tys,
            },
            SelectedParameters::new(
                CalleeDeclaration::Constructor(member),
                &contextual.params,
                &contextual.declared_params(declared.unwrap_or(&member.params)),
                site_params.as_deref(),
            ),
            &contextual.call_sig,
            None,
        )
    }

    /// Whether `nested_shape` (a postponed call's return type) pairs one of `nested`'s formals
    /// directly inside a matching type-constructor argument with `formal`, so `formal`'s concrete
    /// upper bound can complete `nested`'s omitted type argument without conflating bare nested
    /// formals with enclosing parameter bounds.
    fn producer_result_incorporates_formal_bound(
        nested: &crate::libraries::GenericSig,
        nested_shape: Ty,
        parameter: Ty,
        formal: crate::types::TyParamName,
        outer_formals: &[crate::types::TyParamName],
    ) -> bool {
        fn walk(
            nested: &crate::libraries::GenericSig,
            nested_shape: Ty,
            parameter: Ty,
            formal: crate::types::TyParamName,
            outer_formals: &[crate::types::TyParamName],
            inside_type_arg: bool,
        ) -> bool {
            let peel_nested = match nested_shape.kind() {
                TyKind::PlatformNullable(inner)
                | TyKind::MutabilityFlexible(inner)
                | TyKind::OutProjection(inner) => inner,
                TyKind::InProjection(_) => return false,
                _ => nested_shape,
            };
            let peel_param = match parameter.kind() {
                TyKind::PlatformNullable(inner)
                | TyKind::MutabilityFlexible(inner)
                | TyKind::OutProjection(inner) => inner,
                TyKind::Nullable(inner)
                    if !inside_type_arg && !matches!(peel_nested.kind(), TyKind::Nullable(_)) =>
                {
                    inner
                }
                TyKind::InProjection(_) => return false,
                _ => parameter,
            };
            if peel_nested != nested_shape || peel_param != parameter {
                return walk(
                    nested,
                    peel_nested,
                    peel_param,
                    formal,
                    outer_formals,
                    inside_type_arg,
                );
            }
            if let (TyKind::Nullable(nested_inner), TyKind::Nullable(param_inner)) =
                (nested_shape.kind(), parameter.kind())
            {
                return walk(
                    nested,
                    nested_inner,
                    param_inner,
                    formal,
                    outer_formals,
                    inside_type_arg,
                );
            }
            if inside_type_arg {
                if let (
                    TyKind::TyParam(inner, _) | TyKind::Var(inner, _),
                    TyKind::TyParam(outer, bound) | TyKind::Var(outer, bound),
                ) = (nested_shape.kind(), parameter.kind())
                {
                    return outer == formal
                        && nested.formals.contains(&inner)
                        && bound != Ty::nullable(Ty::obj("kotlin/Any"))
                        && !matches!(bound.kind(), TyKind::StarProjection(_) | TyKind::Error)
                        && !ty_mentions_param(bound, &nested.formals)
                        && !ty_mentions_param(bound, outer_formals);
                }
            }
            if let (TyKind::Obj(nested_owner, nested_args), TyKind::Obj(param_owner, param_args)) =
                (nested_shape.kind(), parameter.kind())
            {
                if nested_owner == param_owner && nested_args.len() == param_args.len() {
                    return nested_args
                        .iter()
                        .zip(param_args.iter())
                        .any(|(&n_arg, &p_arg)| {
                            walk(nested, n_arg, p_arg, formal, outer_formals, true)
                        });
                }
            }
            false
        }

        walk(
            nested,
            nested_shape,
            parameter,
            formal,
            outer_formals,
            false,
        )
    }
}

/// Whether `ty` has a flexible occurrence of the type parameter `formal`.
fn mentions_flexibly(ty: Ty, formal: &String) -> bool {
    match ty.kind() {
        crate::types::TyKind::PlatformNullable(inner) => {
            ty_mentions_param(inner, std::slice::from_ref(formal))
        }
        crate::types::TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|&argument| mentions_flexibly(argument, formal)),
        crate::types::TyKind::Nullable(inner)
        | crate::types::TyKind::InProjection(inner)
        | crate::types::TyKind::OutProjection(inner) => mentions_flexibly(inner, formal),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
