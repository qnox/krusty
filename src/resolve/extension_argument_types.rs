//! The argument types of a call on a receiver that is typed outside the qualified member path: a
//! safe call, and a call on a classifier's value. One shaping decision covers the whole call.

use super::*;

impl Checker<'_> {
    pub(super) fn ext_arg_tys(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        member: ExtensionMember<'_>,
        args: &[ExprId],
        explicit_type_args: &[Ty],
        result_constraint: CallResultConstraint,
    ) -> Vec<Ty> {
        let ExtensionMember { receiver, name } = member;
        let partial: Vec<Option<Ty>> = args
            .iter()
            .map(|&x| {
                (!matches!(
                    self.file.expr(x),
                    Expr::Lambda { .. } | Expr::CallableRef { .. } | Expr::Elvis { .. }
                ))
                .then(|| self.check_call_argument_or_postpone_context_sensitive_name(scope, x))
                .flatten()
            })
            .collect();
        let arg_names = self.file.call_arg_names.get(&call.0).cloned();
        let (method_sig, generic_member) = self.module_member_lambda_plan(
            scope,
            call,
            receiver,
            name,
            PartialArguments {
                args,
                types: &partial,
            },
            result_constraint.expected(),
        );
        // One decision for the whole call — see `Checker::call_lambda_shaping`.
        let shaping = self.call_lambda_shaping(
            scope,
            call,
            (
                receiver,
                name,
                lambda_call_shapes::ValueMemberFamilyScope::ExplicitReceiver,
            ),
            UntypedLambdaCall {
                args,
                partial: &partial,
                arg_names: arg_names.as_deref(),
                trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
                type_args: explicit_type_args,
                expected: result_constraint.expected(),
            },
            result_constraint,
            method_sig
                .as_ref()
                .map(|member| (member, generic_member.as_ref())),
        );
        let module_shape = shaping.module;
        let shape = shaping.extension;
        let pts = shape.as_ref().and_then(|shape| shape.param_types.as_ref());
        let receivers = shape.as_ref().and_then(|shape| shape.receivers.as_ref());
        let expected_types = shape
            .as_ref()
            .and_then(|shape| shape.expected_types.as_ref());
        let context_counts = shape
            .as_ref()
            .and_then(|shape| shape.context_counts.as_ref());
        // A SEMANTIC-PROVIDER member's lambda shape (`re?.replace(s) { m -> m.value }`). The
        // providers above answer source members and extensions only, so a `?.` call to a library
        // member whose parameter is a function type or a Java SAM interface left its lambda
        // unshaped and the parameters typed as `Any` — one `?` away from what the qualified path
        // already does. Callable precedence is a WHOLE-CALL decision: once a source member or an
        // extension supplies a shape, never fill an empty slot from a different provider candidate.
        // This is the qualified path's rule too and keeps two-lambda calls from combining
        // expectations belonging to callables that cannot both be selected.
        let provider_member_expectations = shaping.provider;
        let shaping_provider_parameters = shaping.provider_parameters;
        // The selected candidate's lambdas are checked in order under the call's inference
        // variables, by the same analysis as on a qualified call.
        let provider_postponed = shaping.provider_postponed;
        let mut postponed = explicit_receiver_postponed::ExplicitReceiverPostponed::new(
            call,
            module_shape
                .as_ref()
                .and_then(|module| module.postponed.as_ref())
                .or(shape.as_ref())
                .or(provider_postponed.as_ref()),
            None,
            Some(name),
        );
        // An inline callee splices its lambdas into the caller's frame, so a captured local stays
        // directly assignable and `break`/`continue` reach the enclosing loop exactly as on the
        // qualified path.
        let previous_lambda_mutation =
            self.enter_shaped_lambda_mutation(module_shape.as_ref(), shape.as_ref(), args.len());
        let mut checked: Vec<Ty> = args
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                if let Some(inlined) =
                    shaped_argument_inlining(module_shape.as_ref(), shape.as_ref(), i)
                {
                    self.argument_lambda_inlining.insert(x, inlined);
                }
                if matches!(self.file.expr(x), Expr::CallableRef { .. }) {
                    let expected = module_shape
                        .as_ref()
                        .and_then(|shape| shape.expected_types.get(i))
                        .copied()
                        .flatten()
                        .or_else(|| {
                            expected_types
                                .and_then(|types| types.get(i))
                                .copied()
                                .flatten()
                        })
                        .or_else(|| {
                            provider_member_expectations
                                .as_ref()
                                .and_then(|all| all.get(i))
                                .and_then(Option::as_ref)
                                .and_then(|expectation| expectation.callable_type)
                        });
                    if let Some(expected) = expected {
                        return self.expr_expected(scope, x, expected);
                    }
                }
                if matches!(self.file.expr(x), Expr::Lambda { .. }) {
                    if let Some(checked) = postponed.check_lambda(self, scope, x, i) {
                        return checked;
                    }
                }
                let module_pt = module_shape
                    .as_ref()
                    .and_then(|shape| shape.param_types.get(i))
                    .and_then(Option::as_deref);
                let pt = module_pt.or_else(|| {
                    pts.and_then(|parameters| parameters.get(i))
                        .filter(|parameters| !parameters.is_empty())
                        .map(Vec::as_slice)
                });
                let expected_callable = module_shape
                    .as_ref()
                    .and_then(|shape| shape.expected_types.get(i))
                    .copied()
                    .flatten()
                    .or_else(|| {
                        expected_types
                            .and_then(|types| types.get(i))
                            .copied()
                            .flatten()
                    });
                // A conditional argument is contextually typed by the selected parameter as a
                // WHOLE. Probing an Elvis eagerly can force a return-only generic on one branch to
                // report before the member candidate supplies its element type (`addAll(null ?:
                // emptyList())`). Lambdas and callable references are already postponed above; an
                // Elvis needs the same treatment for its branch result constraints.
                if matches!(self.file.expr(x), Expr::Elvis { .. }) {
                    if let Some(expected) = expected_callable {
                        return self.expr_expected(scope, x, expected);
                    }
                }
                if pt.is_none() && matches!(self.file.expr(x), Expr::Lambda { .. }) {
                    if let Some((expected, TyKind::Fun(signature))) =
                        expected_callable.map(|ty| (ty.non_null(), ty.non_null().kind()))
                    {
                        crate::trace_compiler!(
                            "lambda_apply",
                            "qualified call={name} argument={i} instantiated expectation={expected:?}",
                        );
                        return self.check_argument_expected(
                            scope,
                            x,
                            expected,
                            signature.has_receiver,
                            Some(name),
                        );
                    }
                }
                match pt {
                    Some(pt) if matches!(self.file.expr(x), Expr::Lambda { .. }) => {
                        let lambda_receiver = if module_pt.is_some() {
                            module_shape
                                .as_ref()
                                .and_then(|shape| shape.receivers.get(i))
                                .copied()
                                .flatten()
                        } else {
                            receivers.and_then(|items| items.get(i)).copied().flatten()
                        };
                        if module_pt.is_some() {
                            if let Some(signature) = module_shape
                                .as_ref()
                                .and_then(|shape| shape.signatures.get(i))
                                .copied()
                                .flatten()
                            {
                                let inlined = module_shape
                                    .as_ref()
                                    .and_then(|shape| shape.inlined.get(i))
                                    .copied()
                                    .unwrap_or(false);
                                return self.with_argument_lambda(x, inlined, |checker| {
                                    checker.check_lambda_with_function_type_and_params_labeled(
                                        scope,
                                        x,
                                        signature,
                                        pt,
                                        lambda_receiver.is_some(),
                                        Some(name),
                                    )
                                });
                            }
                        }
                        // A shape carries any CONTEXT parameters ahead of the receiver, and the
                        // receiver ahead of the written parameters. Reading past one entry only
                        // would hand `context(P) R.(X) -> T` its own receiver as a value parameter.
                        let context_count = (module_pt.is_none())
                            .then(|| context_counts.and_then(|counts| counts.get(i)).copied())
                            .flatten()
                            .unwrap_or_default()
                            .min(pt.len());
                        let value_start = context_count + usize::from(lambda_receiver.is_some());
                        if context_count > 0 {
                            self.check_lambda_with_implicit_receivers_labeled(
                                scope,
                                x,
                                LambdaShape {
                                    context_types: &pt[..context_count],
                                    extension_receiver: lambda_receiver,
                                    value_types: pt.get(value_start..).unwrap_or_default(), expected_function: None, },
                                false,
                                Some(name),
                            )
                        } else if let Some(lambda_receiver) = lambda_receiver {
                            self.check_lambda_with_receiver_labeled(
                                scope,
                                x,
                                lambda_receiver,
                                pt.get(1..).unwrap_or_default(),
                                Some(name),
                            )
                        } else {
                            self.check_lambda_with_types_labeled(scope, x, pt, Some(name))
                        }
                    }
                    _ => {
                        match provider_member_expectations
                            .as_ref()
                            .and_then(|all| all.get(i))
                            .and_then(Option::as_ref)
                        {
                            Some(expectation) => {
                                let expectation = expectation.clone();
                                self.check_functional_argument_with_expectation(
                                    scope,
                                    x,
                                    &expectation,
                                    Some(name),
                                )
                            }
                            None => match self.unshaped_member_argument(
                                scope,
                                call,
                                shaping_provider_parameters.as_deref(),
                                (i, x),
                                Some(name),
                            ) {
                                Some(natural) => natural,
                                None => partial[i]
                                    .unwrap_or_else(|| self.check_postponed_argument(scope, x)),
                            },
                        }
                    }
                }
            })
            .collect();
        postponed.settle(
            self,
            scope,
            (name, result_constraint.expected()),
            args,
            &mut checked,
        );
        self.allow_lambda_mutation = previous_lambda_mutation;
        checked
    }
}
