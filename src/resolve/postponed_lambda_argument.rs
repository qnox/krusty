//! One lambda argument analyzed under its call's inference variables (kotlinc's PCLA), and the
//! settlement of the variables the call's lambdas constrained. A bare call and a call with an
//! explicit receiver run the same two operations; only the selected shape feeding them differs.

use super::postponed_constraints::{
    DeclaredLambdaParameters, PostponedLambdaTypes, PostponedRefinementSite,
};
use super::*;

/// How a lambda argument's body may share its caller's frame.
#[derive(Clone, Copy)]
pub(super) struct LambdaInlining {
    /// The argument's lambda is spliced into the caller's frame.
    pub(super) argument_inlined: bool,
    /// The body may change captured locals in place instead of boxing them.
    pub(super) allows_mutation: bool,
}

/// One lambda argument and the selected callable's contextual types for it.
pub(super) struct PostponedLambdaArgument<'a> {
    pub(super) call: ExprId,
    pub(super) argument: ExprId,
    pub(super) label: Option<&'a str>,
    /// Every generic formal of the selected callable.
    pub(super) formals: &'a [crate::types::TyParamName],
    /// The declared parameter this argument binds.
    pub(super) declared: Option<Ty>,
    /// The formals only the call's expected result solved: each bounds a lambda's result from
    /// above, and a lambda producing one keeps its own result type.
    pub(super) expected_only: &'a [crate::types::TyParamName],
    pub(super) types: PostponedLambdaTypes,
    pub(super) context_count: usize,
    pub(super) suspend: bool,
    pub(super) inlining: LambdaInlining,
}

/// The state one call's lambda arguments share: the solutions fixed so far and the aggregate of
/// the constraints their bodies produced.
pub(super) struct PostponedCallState<'a> {
    pub(super) known: &'a mut crate::symbol_resolver::GSigBinds,
    pub(super) aggregate: &'a mut PostponedCallConstraints,
}

/// The call whose postponed arguments settle, with what selection knows of it.
pub(super) struct PostponedCallSettlement<'a> {
    pub(super) call: ExprId,
    pub(super) name: &'a str,
    pub(super) label: Option<&'a str>,
    pub(super) arguments: &'a [ExprId],
    pub(super) shape: Option<&'a crate::symbol_resolver::LambdaCallShape>,
    pub(super) known_signature: Option<&'a Signature>,
    pub(super) parameter_by_argument: Option<&'a [usize]>,
    pub(super) declared: Option<DeclaredLambdaParameters<'a>>,
    /// The expected type of the call; a call checked without one is a probe whose member errors
    /// wait for the statement to commit.
    pub(super) expected: Option<Ty>,
}

impl Checker<'_> {
    /// Select a callable reference under the call's open formals and retain its constraints.
    pub(super) fn check_postponed_reference_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, argument): (ExprId, ExprId),
        formals: &[crate::types::TyParamName],
        (expected, open_result_declared): (Ty, Option<Ty>),
        aggregate: &mut PostponedCallConstraints,
    ) -> (Ty, Ty) {
        let (instantiated, collects) = PostponedCallConstraints::enter_for_type(
            self.postponed_call_site(call, argument),
            &mut self.postponed_call_constraints,
            formals,
            expected,
        );
        let instantiated_open_declared = open_result_declared.map(|declared| {
            if collects {
                self.postponed_call_constraints
                    .last()
                    .map_or(declared, |frame| frame.instantiate_type(declared))
            } else {
                declared
            }
        });
        let diagnostic_mark = collects.then_some(self.diags.diags.len());
        let nominal = self.with_open_reference_declared_shape(
            argument,
            instantiated_open_declared,
            |checker| checker.expr_expected(scope, argument, instantiated),
        );
        if let Some(mark) = diagnostic_mark {
            self.postponed_diagnostics
                .capture_since(argument, self.diags, mark);
        }
        let mut function = self
            .expression_function_type(scope, argument, nominal)
            .unwrap_or(nominal);
        if collects {
            let frame = self
                .postponed_call_constraints
                .pop()
                .expect("postponed callable-reference binding frame");
            function = self.merge_postponed_function_argument(argument, function, aggregate, frame);
            aggregate.constrain_callable_reference(
                &self.fed_source(),
                argument,
                formals,
                expected,
                crate::types::ty_declared_at_call(function, self.call_site(call)),
            );
        }
        (nominal, function)
    }

    /// Publish the selected reference's evidence for arguments that follow it.
    pub(super) fn record_reference_argument_bindings(
        &self,
        (signature, parameter, declared): (&crate::libraries::GenericSig, usize, Ty),
        (vararg_index, whole_argument): (Option<usize>, bool),
        type_arguments: &[Ty],
        reference: CallArgKind,
        (known, constraints): (
            &mut crate::symbol_resolver::GSigBinds,
            Option<&mut crate::fx_hash::HashSet<crate::types::TyParamName>>,
        ),
    ) {
        let source = self.fed_source();
        let actual = reference.inference_type(&source, declared);
        let constrained = crate::symbol_resolver::update_preliminary_argument_bindings(
            &source,
            signature,
            type_arguments,
            (parameter, actual, whole_argument),
            vararg_index,
            known,
        );
        if let Some(constraints) = constraints {
            constraints.extend(constrained);
        }
    }

    /// Check a lambda argument against the callable's expected function type with the call's open
    /// formals instantiated as variables, so its body's calls constrain them.
    pub(super) fn check_postponed_lambda_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: PostponedLambdaArgument<'_>,
        state: PostponedCallState<'_>,
    ) -> Ty {
        let PostponedLambdaArgument {
            call,
            argument,
            label,
            formals,
            declared,
            expected_only,
            types,
            context_count,
            suspend,
            inlining,
        } = lambda;
        let bounded = self.delegate_receiver_expectation != Some(call)
            && declared
                .and_then(|parameter| {
                    parameter.fun_ret().or_else(|| {
                        crate::symbol_resolver::function_shape(&self.fed_source(), parameter)
                            .and_then(Ty::fun_ret)
                    })
                })
                .is_some_and(|result| ty_mentions_param(result, expected_only));
        // Only the still-open declaration variables belong to the postponed frame; freshening a
        // formal already replaced by an enclosing type parameter turns that fixed caller identity
        // back into a callee-owned variable.
        let open_formals = formals
            .iter()
            .filter(|formal| !state.known.contains_key(formal.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let (entered, collects) = PostponedCallConstraints::enter_lambda(
            self.postponed_call_site(call, argument),
            &mut self.postponed_call_constraints,
            &open_formals,
            types,
        );
        let PostponedLambdaTypes {
            parameters,
            expected,
            fixed,
            receiver,
        } = entered;
        self.argument_lambda_inlining
            .insert(argument, inlining.argument_inlined);
        let checked = self.with_lambda_mutation(inlining.allows_mutation, |c| {
            // A nullable or Java platform-nullable parameter (`T?`, `V!`, `((A) -> B)?`) still
            // gives a lambda literal its underlying function signature as its contextual shape.
            if let Some(TyKind::Fun(signature)) = expected.map(|ty| ty.non_null().kind()) {
                return if fixed == expected {
                    {
                        let result_constraint =
                            c.lambda_result_constraint(scope, argument, signature.ret, bounded);
                        c.check_lambda_with_function_type_and_params_mode_labeled(
                            scope,
                            argument,
                            super::FunctionLambdaShape {
                                signature,
                                specialized_params: &parameters,
                                has_receiver: receiver.is_some(),
                                result_constraint,
                            },
                            label,
                        )
                    }
                } else {
                    c.check_lambda_with_function_type_and_params_labeled(
                        scope,
                        argument,
                        signature,
                        &parameters,
                        receiver.is_some(),
                        label,
                    )
                };
            }
            let context_count = context_count.min(parameters.len());
            let contexts = &parameters[..context_count];
            let values = parameters
                .get(context_count + usize::from(receiver.is_some())..)
                .unwrap_or_default();
            crate::trace_compiler!(
                "lambda_apply",
                "argument={argument:?} selected_top receiver={receiver:?} contexts={contexts:?} values={values:?} suspend={suspend}",
            );
            c.check_lambda_with_implicit_receivers_labeled(
                scope,
                argument,
                LambdaShape {
                    context_types: contexts,
                    extension_receiver: receiver,
                    value_types: values,
                    expected_function: None,
                },
                suspend,
                label,
            )
        });
        Self::publish_uncontextualized_argument_binding(formals, declared, checked, state.known);
        if !collects {
            return checked;
        }
        let inferred = self
            .postponed_call_constraints
            .pop()
            .expect("postponed lambda binding frame");
        crate::trace_compiler!(
            "lambda_apply",
            "argument={argument:?} postponed lower={:?} upper={:?}",
            inferred.lower,
            inferred.upper,
        );
        let checked =
            self.merge_postponed_function_argument(argument, checked, state.aggregate, inferred);
        if let Some(declared) = declared {
            state.aggregate.constrain_function_result(
                &self.fed_source(),
                argument,
                &open_formals,
                declared,
                crate::types::ty_declared_at_call(checked, self.call_site(call)),
            );
        }
        checked
    }

    /// Solve the variables the call's lambdas constrained and give selection the solved argument
    /// types, so a formal only the lambdas speak about reaches the call's result. A formal no
    /// lambda solved is recorded on the call, and a member the postponed types left unresolved is
    /// reported once the call is committed. Returns the solutions the lambdas produced.
    pub(super) fn settle_postponed_call_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        settlement: PostponedCallSettlement<'_>,
        arg_tys: &mut [Ty],
        state: PostponedCallState<'_>,
    ) -> crate::symbol_resolver::GSigBinds {
        let PostponedCallSettlement {
            call,
            name,
            label,
            arguments,
            shape,
            known_signature,
            parameter_by_argument,
            declared,
            expected,
        } = settlement;
        let solutions = self.refine_postponed_function_arguments(
            PostponedRefinementSite {
                scope,
                call_name: name,
                call_label: label,
                arguments,
                selected_shape: shape,
                known_signature,
                parameter_by_argument,
            },
            arg_tys,
            state.known,
            state.aggregate,
        );
        if let Some(declared) = declared {
            let unresolved = self.unresolved_value_lambda_formals(
                scope,
                arguments,
                declared,
                &solutions,
                state.known,
                state.aggregate,
            );
            if !unresolved.open_result_formals.is_empty() {
                self.open_lambda_result_call_formals
                    .insert(call, unresolved.open_result_formals);
            }
            if !unresolved.formals.is_empty() {
                self.unbound_value_lambda_call_formals
                    .insert(call, unresolved.formals);
            }
        }
        // Without an expectation this check is a probe: an enclosing call may still bind the
        // formal and re-check the call, so a member error the finalized recheck could not answer
        // remains outside the shared sink until the statement commits.
        let deferred_mark = expected.is_none().then_some(self.diags.diags.len());
        for error in state.aggregate.deferred_member_errors.drain(..) {
            let diagnostic_span = error.span;
            let message = match &error.unconstrained {
                Some(variable) => crate::diagnostic_wording::unresolved_reference_on(
                    &error.name,
                    self.file
                        .language
                        .reference
                        .at_least(crate::kotlin_version::KotlinVersion::V2_5_0)
                        .then(|| {
                            format!(
                                "TypeVariable({})",
                                crate::types::type_parameter_source_name(variable)
                            )
                        })
                        .as_deref(),
                ),
                None if self.expr_types[error.expression.0 as usize] == Ty::Error => {
                    unresolved_reference(&error.name)
                }
                None => continue,
            };
            let already_reported = self.postponed_diagnostics.contains(
                self.diags,
                self.file_index,
                diagnostic_span,
                &message.message,
            );
            if !already_reported {
                self.diags.report_error(diagnostic_span, message);
            }
        }
        if let Some(mark) = deferred_mark {
            self.postponed_diagnostics
                .capture_since(call, self.diags, mark);
        }
        let variable_solutions = self.postponed_call_variable_solutions(call, &solutions);
        for (index, argument_ty) in arg_tys.iter_mut().enumerate() {
            let solved =
                crate::symbol_resolver::ty_subst_keep_unbound(*argument_ty, &variable_solutions);
            // This is the postponed-expression commit point: once the shared call constraints
            // solve a lambda's parameter shape, its checked expression type must agree with the
            // finalized argument passed to overload selection. Leaving the earlier probe in
            // `expr_types` lets the selector resurrect a callee-owned inference variable and
            // recheck the body against a stale type.
            if solved != *argument_ty
                && arguments.get(index).is_some_and(|argument| {
                    matches!(self.file.expr(*argument), Expr::Lambda { .. })
                })
            {
                self.set(arguments[index], solved);
            }
            *argument_ty = solved;
        }
        solutions
    }
}
