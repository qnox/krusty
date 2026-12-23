//! Probing, projection, and commitment of callable-reference constructor arguments.

use super::*;

/// Inputs needed to check a non-lambda argument of an unqualified constructor call.
pub(super) struct UnqualifiedConstructorArgumentCheck<'a> {
    pub(super) call: ExprId,
    pub(super) argument: ExprId,
    pub(super) argument_index: usize,
    pub(super) declared: Ty,
    pub(super) expected: Option<Ty>,
    pub(super) plan: Option<&'a constructor_arguments::ConstructionExpectations>,
    pub(super) classifier: Option<TypeName>,
    pub(super) typed_args: &'a std::cell::RefCell<Vec<Ty>>,
}

/// Inputs needed to probe an open-formal callable-reference argument of a source constructor.
pub(super) struct SourceConstructorCallableRefProbe<'a> {
    pub(super) call: ExprId,
    pub(super) argument: ExprId,
    pub(super) type_params: &'a [String],
    pub(super) explicitly_bound: &'a [bool],
    pub(super) expected_bindings: &'a HashMap<crate::types::TyParamName, Ty>,
    pub(super) expected: Ty,
    pub(super) probed_actual: Ty,
    pub(super) probed_callable_references: &'a mut HashMap<ExprId, Ty>,
}

impl Checker<'_> {
    /// Probes a callable-reference argument inside a postponed constraint frame for any
    /// constructor type parameters still open in `expected_callable`, buffering frame diagnostics
    /// until the constructor selects a concrete parameter shape.
    pub(super) fn probe_postponed_callable_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        argument: ExprId,
        open_formals: &[crate::types::TyParamName],
        expected_callable: Ty,
    ) -> Ty {
        let (instantiated_expectation, collect_postponed) =
            PostponedCallConstraints::enter_for_type(
                self.postponed_call_site(call, argument),
                &mut self.postponed_call_constraints,
                open_formals,
                expected_callable,
            );
        let diagnostic_mark = collect_postponed.then_some(self.diags.diags.len());
        let checked = self.expr_expected(scope, argument, instantiated_expectation);
        if let Some(mark) = diagnostic_mark {
            self.postponed_diagnostics
                .capture_since(argument, self.diags, mark);
        }
        if collect_postponed {
            self.postponed_call_constraints
                .pop()
                .expect("postponed callable-reference binding frame");
        }
        checked
    }

    /// Probes an unchecked or unshaped callable-reference argument of a source constructor against
    /// its functional or SAM expectation when inference has left it open so far.
    pub(super) fn probe_source_constructor_callable_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        argument: ExprId,
        open_formals: &[crate::types::TyParamName],
        shape: Ty,
        actual: Ty,
    ) -> Ty {
        if !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            return actual;
        }
        if actual != Ty::Error
            && self
                .expression_function_type(scope, argument, actual)
                .is_some()
        {
            return actual;
        }
        let Some(expected_callable) = self
            .functional_parameter_shape(shape)
            .filter(|ty| ty.is_fun())
        else {
            return actual;
        };
        self.probe_postponed_callable_reference(
            scope,
            call,
            argument,
            open_formals,
            expected_callable,
        )
    }

    /// Probes an open-formal callable-reference argument of a source constructor and records its
    /// refined provisional type when probing produces a new shape.
    pub(super) fn probe_open_source_constructor_callable_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        probe: SourceConstructorCallableRefProbe<'_>,
    ) {
        let SourceConstructorCallableRefProbe {
            call,
            argument,
            type_params,
            explicitly_bound,
            expected_bindings,
            expected,
            probed_actual,
            probed_callable_references,
        } = probe;
        if !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            return;
        }
        let open_formals = type_params
            .iter()
            .enumerate()
            .filter(|(index, formal)| {
                !explicitly_bound.get(*index).copied().unwrap_or(false)
                    && !expected_bindings.contains_key(formal.as_str())
            })
            .map(|(_, formal)| crate::types::TyParamName::from(formal))
            .collect::<Vec<_>>();
        let probed = self.probe_source_constructor_callable_reference(
            scope,
            call,
            argument,
            &open_formals,
            expected,
            probed_actual,
        );
        if probed != probed_actual {
            probed_callable_references.insert(argument, probed);
        }
    }

    /// Builds the common [`CallArgKind`] for a constructor argument expression at checked type
    /// `actual`, preserving functional conversion views for callable references and semantic types
    /// for integer literals.
    pub(super) fn constructor_argument_kind_with_actual(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        actual: Ty,
    ) -> CallArgKind {
        if let Some(function) = self.expression_function_type(scope, argument, actual) {
            if let Some(kind) = self.function_argument_kind(argument, actual, function) {
                return kind;
            }
        }
        match call_arg_kind(self.file, argument, actual) {
            CallArgKind::IntegerLiteral { ty, constant } => {
                CallArgKind::integer_constant(self.integer_literal_semantic_type(ty), constant)
            }
            kind => kind,
        }
    }

    /// Projects a functional/SAM parameter shape and its callable-reference value through the shared
    /// `CallArgKind::inference_pair` rule so source constructors agree with provider calls on
    /// `(P) -> R` vs nominal SAM inputs.
    pub(super) fn constructor_functional_inference_pair(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        shape: Ty,
        actual: Ty,
    ) -> (Ty, Ty) {
        self.constructor_argument_kind_with_actual(scope, argument, actual)
            .inference_pair(&self.fed_source(), shape)
    }

    /// Commits a callable-reference argument against the constructor's settled parameter shape and
    /// discards any probe-time diagnostics captured under open type variables.
    pub(super) fn recheck_constructor_callable_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
        already_contextual: bool,
    ) -> Option<Ty> {
        if already_contextual || !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            return None;
        }
        self.postponed_diagnostics.discard(argument);
        let expected = self
            .functional_parameter_shape(expected)
            .unwrap_or(expected);
        Some(self.expr_expected(scope, argument, expected))
    }

    /// Commits every callable-reference argument of a selected provider constructor against its
    /// settled parameter type before final assignability checking.
    pub(super) fn recheck_selected_constructor_callable_references(
        &mut self,
        scope: &CheckerScope<'_>,
        args: &[ExprId],
        argument_types: &[Ty],
    ) {
        for (&argument, &parameter) in args.iter().zip(argument_types) {
            self.recheck_constructor_callable_reference(scope, argument, parameter, false);
        }
    }

    /// Probes qualified constructor arguments, giving callable references any unanimous functional
    /// constructor shape so overloaded/adapted references resolve before constructor selection.
    pub(super) fn qualified_source_constructor_arg_types(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        internal: TypeName,
        args: &[ExprId],
        arg_names: Option<&[Option<String>]>,
    ) -> Vec<Ty> {
        let has_callable_ref = args
            .iter()
            .any(|&argument| matches!(self.file.expr(argument), Expr::CallableRef { .. }));
        if !has_callable_ref {
            return self.arg_tys(scope, args);
        }
        let expectations = self.construction_argument_expectations(
            internal,
            args.len(),
            arg_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
        );
        args.iter()
            .enumerate()
            .map(|(index, &argument)| {
                if matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
                    if let Some(plan) = expectations.as_ref() {
                        if let Some(shape) =
                            plan.symbolic.get(index).copied().flatten().or_else(|| {
                                plan.params
                                    .get(index)
                                    .and_then(|slot| slot.map(|(ty, _)| ty))
                            })
                        {
                            if let Some(expected_callable) = self
                                .functional_parameter_shape(shape)
                                .filter(|ty| ty.is_fun())
                            {
                                return self.probe_postponed_callable_reference(
                                    scope,
                                    call,
                                    argument,
                                    &plan.type_params,
                                    expected_callable,
                                );
                            }
                        }
                    }
                }
                self.expr(scope, argument)
            })
            .collect()
    }

    /// Checks a non-lambda argument of an unqualified constructor call, supplying any already-bound
    /// contextual expectation or probing an open-formal callable reference against its expected
    /// functional shape without prematurely erasing open type variables.
    pub(super) fn check_unqualified_constructor_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        check: UnqualifiedConstructorArgumentCheck<'_>,
    ) -> Ty {
        let UnqualifiedConstructorArgumentCheck {
            call,
            argument,
            argument_index,
            declared,
            expected,
            plan,
            classifier,
            typed_args,
        } = check;
        let Some((plan, internal)) = plan.zip(classifier) else {
            return self.expr_expected(scope, argument, declared);
        };
        let Some(shape) = plan.symbolic.get(argument_index).copied().flatten() else {
            return self.expr_expected(scope, argument, declared);
        };
        if !shape.mentions_ty_param() {
            return self.expr_expected(scope, argument, shape);
        }
        // A sibling producer whose own variables are still open (`idF()` typed `(T) -> T`) is not
        // evidence for this constructor's variables: unifying its provisional result would bind
        // them to the producer's private variable and complete this argument against it. It
        // constrains the constructor in the postponed-producer round once selection ran.
        let siblings = match self.file.expr(call) {
            Expr::Call { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let actuals: Vec<Option<Ty>> = typed_args
            .borrow()
            .iter()
            .enumerate()
            .map(|(slot, &actual)| {
                let open_producer = siblings.get(slot).is_some_and(|&sibling| {
                    self.unbound_contextual_result_signature(sibling).is_some()
                });
                (actual != Ty::Error && !open_producer).then_some(actual)
            })
            .collect();
        let binds =
            self.construction_type_param_binds(scope, call, internal, expected, plan, &actuals);
        let shaped = crate::types::ty_subst_keep_unbound(shape, &binds);
        if !plan
            .type_params
            .iter()
            .any(|formal| ty_mentions_param(shaped, std::slice::from_ref(formal)))
        {
            return self.expr_expected(scope, argument, shaped);
        }
        if matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            if let Some(expected_callable) = self
                .functional_parameter_shape(shaped)
                .filter(|ty| ty.is_fun())
            {
                let open_formals = plan
                    .type_params
                    .iter()
                    .filter(|formal| !binds.contains_key((*formal).as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                return self.probe_postponed_callable_reference(
                    scope,
                    call,
                    argument,
                    &open_formals,
                    expected_callable,
                );
            }
        }
        self.expr(scope, argument)
    }

    pub(super) fn check_selected_constructor_lambdas(
        &mut self,
        scope: &CheckerScope<'_>,
        args: &[ExprId],
        argument_types: &[Ty],
    ) {
        // A lambda argument whose checking the argument pass DEFERRED (still unchecked now) gets its
        // first check here, against the selected constructor's parameter: a SAM-interface parameter
        // contributes its method's parameter types — the conversion `expect_call_arg` applies after
        // method-call selection — any other parameter is the expectation. An already-checked
        // argument (every non-deferred call shape) is left as it is.
        let recheck = |c: &mut Self, parameter: Ty, argument: ExprId| {
            if matches!(c.file.expr(argument), Expr::Lambda { .. })
                && c.expr_types[argument.0 as usize] == Ty::Error
            {
                crate::trace_compiler!(
                    "lambda_apply",
                    "selected constructor lambda argument={argument:?} parameter={parameter:?}"
                );
                if c.semantic_sam_signature(parameter).is_some() {
                    // `expect_call_arg` ignores the provisional actual for a selected SAM and checks
                    // the body against the SAM method. Pass the current slot only to preserve that
                    // shared call-argument boundary.
                    let actual = c.expr_types[argument.0 as usize];
                    c.expect_call_arg(scope, parameter, argument, actual);
                } else {
                    c.check_argument_expected(scope, argument, parameter, false, None);
                }
            }
        };
        for (&argument, &parameter) in args.iter().zip(argument_types) {
            recheck(self, parameter, argument);
        }
    }

    /// Collects one classifier-constructor constraint across declaration ownership. Generic-call
    /// unification deliberately ignores a self equation, but a constructor result must still retain
    /// a lexically fixed class parameter when both the selected symbolic parameter and its argument
    /// carry that exact stable identity (`Wrapper<T>(value: T)`).
    pub(super) fn constrain_constructor_parameter(
        declared: Ty,
        actual: Ty,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) {
        match (declared.non_null().kind(), actual.non_null().kind()) {
            (TyKind::TyParam(formal, _), TyKind::TyParam(actual_name, _))
            | (TyKind::Var(formal, _), TyKind::Var(actual_name, _))
                if actual_name == formal =>
            {
                bindings.insert(crate::types::TyParamName::new(&formal), actual.non_null());
                return;
            }
            (
                TyKind::Obj(declared_owner, declared_args),
                TyKind::Obj(actual_owner, actual_args),
            ) if declared_owner == actual_owner => {
                for (&declared, &actual) in declared_args.iter().zip(actual_args) {
                    Self::constrain_constructor_parameter(declared, actual, bindings);
                }
            }
            (TyKind::InProjection(declared), TyKind::InProjection(actual))
            | (TyKind::OutProjection(declared), TyKind::OutProjection(actual)) => {
                Self::constrain_constructor_parameter(declared, actual, bindings);
            }
            _ => {}
        }
        crate::symbol_resolver::unify_inferred_ty(declared, actual, bindings);
    }
}
