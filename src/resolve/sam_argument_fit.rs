//! Whether an argument reaches a SAM parameter through Kotlin's function-value conversion.

use super::*;
use crate::types::TyKind;

/// The written value-parameter count of one lambda, beside the function shape it is checked against.
pub(super) struct LambdaValueArity<'a> {
    pub(super) expression: ExprId,
    pub(super) declared_count: usize,
    pub(super) named_context_count: usize,
    pub(super) bind_types: &'a [Ty],
    pub(super) expected_values: &'a [Ty],
    pub(super) result: LambdaResultConstraint,
    pub(super) suspend: bool,
}

impl Checker<'_> {
    pub(super) fn check_lambda_with_sam_signature_labeled(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        signature: &crate::symbol_resolver::SamSignature,
        label: Option<&str>,
    ) -> Ty {
        let params = signature.argument_parameters();
        let TyKind::Fun(expected_function) = signature.argument_function_shape().kind() else {
            unreachable!("function shape constructor")
        };
        if Self::type_is_lexically_fixed(scope, signature.ret) {
            return self.check_lambda_with_fixed_function_type_and_params_labeled(
                scope,
                expression,
                expected_function,
                &params,
                signature.has_receiver,
                label,
            );
        }
        self.check_lambda_with_function_type_and_params_labeled(
            scope,
            expression,
            expected_function,
            &params,
            signature.has_receiver,
            label,
        )
    }

    /// Whether a functional interface's SAM constructor answers this call, outranking the
    /// companion's `invoke`. `(C)(args)` calls the value `C`, so only `invoke` answers it.
    pub(super) fn sam_constructor_answers(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        callee: ExprId,
        classifier: TypeName,
        arguments: &[ExprId],
        argument_types: &[Ty],
    ) -> bool {
        !self
            .file
            .parenthesized_expression_spans
            .contains_key(&callee.0)
            && self.sam_constructor_takes(scope, call, classifier, arguments, argument_types)
    }

    /// Whether the SAM constructor of `classifier` is a candidate for these arguments. A lambda is
    /// judged by its written parameters only: its result is checked after the constructor is chosen.
    fn sam_constructor_takes(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        classifier: TypeName,
        arguments: &[ExprId],
        argument_types: &[Ty],
    ) -> bool {
        let ([argument], [actual]) = (arguments, argument_types) else {
            return false;
        };
        if self
            .semantic_sam_signature(Ty::obj_name(classifier))
            .is_none()
        {
            return false;
        }
        // Written type arguments are part of the constructor's applicability: `Source<String>(f)`
        // takes only a function producing a `String`.
        let type_arguments = self.resolved_explicit_type_args(scope, call);
        let target = if type_arguments.is_empty() {
            Ty::obj_name(classifier)
        } else {
            Ty::obj_args_name(classifier, &type_arguments)
        };
        let Some(sam) = self.semantic_sam_signature(target) else {
            return false;
        };
        let Expr::Lambda { params, .. } = self.file.expr(*argument) else {
            let actual = &self.type_before_initializer_cast(scope, *argument, *actual);
            // A function value's parameters have to accept what the method passes: ask what the
            // constructor itself asks. A reference adapts to the method's shape instead.
            let refused_value = matches!(actual.non_null().kind(), TyKind::Fun(_))
                && !matches!(self.file.expr(*argument), Expr::CallableRef { .. })
                && super::select_sam_constructor(
                    &self.fed_source(),
                    sam.clone()
                        .for_constructor_application(!type_arguments.is_empty()),
                    (!type_arguments.is_empty())
                        .then_some(super::sam_constructors::FixedSamTarget::Explicit(target)),
                    actual.non_null(),
                )
                .is_none();
            return !refused_value && self.sam_argument_fits(scope, target, *actual, *argument);
        };
        let values =
            sam.argument_parameters().len() - sam.context_count - usize::from(sam.has_receiver);
        let arity_fits = params.len() == values || (params.is_empty() && values <= 1);
        let TyKind::Fun(written) = actual.non_null().kind() else {
            return arity_fits;
        };
        let sam_function = sam.argument_function_shape();
        arity_fits
            && (params.is_empty()
                || self.written_lambda_parameters_fit(scope, *argument, written, sam_function))
    }

    pub(super) fn function_value_fits_selected_sam(
        &self,
        argument: ExprId,
        function: Ty,
        sam_function: Ty,
    ) -> bool {
        let TyKind::Fun(signature) = function.kind() else {
            return false;
        };
        let function = if sam_function.fun_ret().is_some_and(|result| {
            crate::symbol_resolver::sam_result_is_discarded(
                result,
                self.sam_argument_allows_unit_coercion(argument),
            )
        }) {
            signature.with_components(signature.params.clone(), Ty::Unit)
        } else {
            function
        };
        self.receiver_is_assignable(function, sam_function)
    }

    /// SAM assignability for a checked type without call-argument conversion context.
    pub(super) fn checked_type_fits_sam(&self, expected: Ty, actual: Ty) -> bool {
        actual.is_fun()
            && crate::symbol_resolver::sam_arg_matches(
                &self.fed_source(),
                expected,
                &crate::symbol_resolver::CallArgKind::Typed(actual),
            )
    }

    /// Whether the callable reference `argument` could be converted to the SAM parameter
    /// `expected` of a candidate that is still being ranked. An input or result the candidate has
    /// not fixed accepts any, so only the shape and the fixed types rule a reference out. A
    /// parameter that is no SAM interface is left to ordinary assignability.
    pub(super) fn sam_method_takes_reference(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
    ) -> bool {
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return true;
        };
        let open = |ty: Ty, any: Ty| if ty.mentions_ty_param() { any } else { ty };
        let shape = Ty::fun_with_shape(
            sam.params
                .iter()
                .map(|&input| open(input, Ty::Nothing))
                .collect(),
            open(sam.ret, Ty::nullable(Ty::obj("kotlin/Any"))),
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        );
        self.postponed_callable_reference_fits(scope, argument, Some(shape), None)
    }

    /// Whether one expression can reach a semantic SAM parameter through Kotlin's function-value
    /// conversion. Candidate providers must share this predicate: a source constructor parameter is
    /// not a different kind of applicability boundary from an ordinary callable parameter.
    pub(super) fn sam_argument_fits(
        &self,
        scope: &CheckerScope<'_>,
        expected: Ty,
        actual: Ty,
        argument: ExprId,
    ) -> bool {
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return false;
        };
        let sam_function = Ty::fun_with_shape(
            sam.params.clone(),
            sam.ret,
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        );
        if self.callable_reference_adapts_to(scope, argument, sam_function) {
            return true;
        }
        let allows_unit_coercion = self.sam_argument_allows_unit_coercion(argument);
        let function = self
            .expression_function_type_for_sam(
                scope,
                argument,
                actual.non_null(),
                sam.params.len(),
                sam.suspend,
            )
            .unwrap_or(actual.non_null());
        // With no written parameter list, Kotlin postpones whether a lambda is `() -> R` or
        // `(T) -> R` with implicit `it` until a candidate supplies the expected shape. The syntax
        // probe represents that state as `Error`; only SAM metadata decides whether the candidate
        // has an admissible zero/one-parameter shape.
        if function == Ty::Error {
            let checked = self.expr_types[argument.0 as usize];
            let return_matches = match checked.non_null().kind() {
                TyKind::Fun(checked) => crate::symbol_resolver::sam_return_matches(
                    &self.fed_source(),
                    sam.ret,
                    checked.ret,
                    allows_unit_coercion,
                ),
                _ => true,
            };
            return sam.params.len() <= 1 && return_matches;
        }
        (!actual.is_nullable() || expected.admits_null())
            && matches!(function.kind(), TyKind::Fun(signature)
            if signature.params.len() == sam.params.len()
                && crate::symbol_resolver::sam_return_matches(
                    &self.fed_source(),
                    sam.ret,
                    signature.ret,
                    allows_unit_coercion,
                )
                && self.written_lambda_parameters_fit(scope, argument, signature, sam_function))
    }

    /// Whether `argument` is a callable reference that fits the `Unit`-returning SAM method of
    /// `expected` only by discarding its own non-`Unit` result. kotlinc ranks a candidate that
    /// needs this Unit adaptation below one that takes the reference as it is. A `Unit?` result
    /// is never coerced, so the reference fits it exactly when its own result is `Unit`.
    pub(super) fn sam_discards_reference_result(
        &self,
        scope: &CheckerScope<'_>,
        expected: Ty,
        argument: ExprId,
    ) -> bool {
        if !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            return false;
        }
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return false;
        };
        if sam.ret != Ty::Unit {
            return false;
        }
        let shape = |result| {
            Ty::fun_with_shape(
                sam.params.clone(),
                result,
                sam.context_count,
                sam.has_receiver,
                sam.suspend,
            )
        };
        self.callable_reference_adapts_to(scope, argument, shape(Ty::Unit))
            && !self.callable_reference_adapts_to(scope, argument, shape(Ty::nullable(Ty::Unit)))
    }

    /// A lambda's written parameter types take the SAM method's parameters as a function type's
    /// do: each must be a supertype of the parameter it receives, so `{ i: Int -> i }` does not
    /// convert to `Function<Any?, Any?>` (or to `Function<*, *>`, whose method takes `Any?`).
    /// The comparison is `sam_parameters_admit`, which classpath candidate selection shares.
    fn written_lambda_parameters_fit(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        lambda: &crate::types::FnSig,
        sam_function: Ty,
    ) -> bool {
        self.written_lambda_parameter_mismatch(scope, argument, lambda, sam_function)
            .is_none()
    }

    /// The lambda's function type, with the SAM method's result, when its written parameter types
    /// do not take the SAM method's parameters.
    pub(super) fn written_lambda_parameter_mismatch(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        lambda: &crate::types::FnSig,
        sam_function: Ty,
    ) -> Option<Ty> {
        let written = self
            .file
            .lambda_param_types
            .get(&argument.0)
            .is_some_and(|types| types.iter().any(Option::is_some));
        let TyKind::Fun(sam) = sam_function.kind() else {
            return None;
        };
        if !written
            || crate::symbol_resolver::sam_parameters_admit_where_open(
                &self.fed_source(),
                &sam.params,
                &lambda.params,
                // A type parameter of the enclosing declaration is a rigid type, not a variable
                // inference fixes later.
                |parameter| {
                    parameter.mentions_ty_param()
                        && !Self::type_is_lexically_fixed(scope, parameter)
                },
            )
        {
            return None;
        }
        Some(sam.with_components(lambda.params.clone(), sam.ret))
    }

    /// Report a lambda whose written parameter types the SAM method's parameters do not fit, as
    /// kotlinc does at the argument. Whether it was reported.
    ///
    /// A destructured lambda is one parameter. Its arity mismatch against the SAM method is
    /// reported while the lambda is checked, before the destructuring diagnostics, so this returns
    /// without a second message and without comparing the lambda to the interface type.
    pub(super) fn report_written_lambda_parameter_mismatch(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        sam_function: Ty,
    ) -> bool {
        let TyKind::Fun(sam) = sam_function.non_null().kind() else {
            return false;
        };
        // The typed function can be rewritten before this commit. The source parameter count is
        // the arity the call boundary already reported, so a destructured lambda must not also be
        // compared with the functional interface.
        let declared_parameters = match self.file.expr(argument) {
            Expr::Lambda { params, .. } => params.len(),
            _ => 0,
        };
        if declared_parameters != 0 && declared_parameters != sam.params.len() {
            return true;
        }
        let TyKind::Fun(lambda) = self.expr_types[argument.0 as usize].non_null().kind() else {
            return false;
        };
        let Some(actual) =
            self.written_lambda_parameter_mismatch(scope, argument, lambda, sam_function)
        else {
            return false;
        };
        if let Some(report) = self.argument_mismatch_message(sam_function, actual) {
            self.diags.report_error(self.span(argument), report);
        }
        true
    }

    /// Report a SAM operand that does not fit an application the caller already fixed. A mismatch
    /// that is only nullability is the whole function type, at the lambda. A different parameter
    /// type is reported on that parameter. Returns whether a diagnostic was reported.
    pub(super) fn report_rejected_sam_application(
        &mut self,
        argument: ExprId,
        signature: &crate::symbol_resolver::SamSignature,
        application: Ty,
        actual: Ty,
    ) -> bool {
        let TyKind::Fun(lambda) = actual.non_null().kind() else {
            return false;
        };
        let source = self.fed_source();
        let views = super::sam_constructors::sam_parameter_views(&source, signature, application);
        let expected_function = Ty::fun_with_shape(
            views.iter().map(|view| view.diagnostic).collect(),
            signature.ret,
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        );
        let mismatches = views
            .iter()
            .enumerate()
            .filter_map(|(index, view)| {
                let lambda_parameter = lambda.params.get(index).copied()?;
                (!self.sam_parameter_accepts(view.check, lambda_parameter)).then_some((
                    index,
                    view,
                    lambda_parameter,
                ))
            })
            .collect::<Vec<_>>();
        if mismatches.is_empty() {
            return false;
        }
        // A nullable type argument stays flexible, so only a parameter that fails the flexible
        // check is a mismatch. When every such mismatch is nullability, the diagnostic names the
        // whole function; a real type difference names that parameter and leaves a nullability
        // mismatch on another parameter unreported.
        let nullability_only = mismatches.iter().all(|(_, view, lambda_parameter)| {
            view.diagnostic.non_null() == lambda_parameter.non_null()
        });
        if nullability_only {
            let actual_function = Ty::fun_with_shape(
                lambda.params.clone(),
                lambda.ret,
                lambda.context_count,
                lambda.has_receiver,
                lambda.suspend,
            );
            if let Some(report) = self.argument_mismatch_message(expected_function, actual_function)
            {
                self.diags.report_error(self.span(argument), report);
            }
            return true;
        }
        let spans = self
            .file
            .lambda_param_spans
            .get(&argument.0)
            .cloned()
            .unwrap_or_default();
        for (index, view, lambda_parameter) in mismatches {
            if view.diagnostic.non_null() == lambda_parameter.non_null() {
                continue;
            }
            let expected_parameter = view.diagnostic;
            let span = spans
                .get(index)
                .copied()
                .unwrap_or_else(|| self.span(argument));
            let context = [lambda_parameter, expected_parameter];
            let actual_name = self.diagnostic_type_name(lambda_parameter, &context);
            let expected_name = self.diagnostic_type_name(expected_parameter, &context);
            self.diags.report_error(
                span,
                crate::diag::NamedMessage {
                    name: crate::diag::names::EXPECTED_PARAMETER_TYPE_MISMATCH,
                    message: format!(
                        "Parameter type mismatch: actual type is '{actual_name}', but '{expected_name}' was expected."
                    ),
                },
            );
        }
        true
    }

    /// A lambda with a different number of value parameters than the function it is checked
    /// against. Reported before the body, so a destructuring diagnostic follows it.
    pub(super) fn report_lambda_value_arity_mismatch(&mut self, mismatch: LambdaValueArity<'_>) {
        let LambdaValueArity {
            expression,
            declared_count,
            named_context_count,
            bind_types,
            expected_values,
            result,
            suspend,
        } = mismatch;
        if named_context_count != 0
            || declared_count == 0
            || declared_count == expected_values.len()
        {
            return;
        }
        let span = self.span(expression);
        if self.diags.diags.iter().any(|diagnostic| {
            diagnostic.span == span
                && diagnostic.name == Some(crate::diag::names::ARGUMENT_TYPE_MISMATCH)
        }) {
            return;
        }
        let declared = &bind_types[..declared_count.min(bind_types.len())];
        let result = match result {
            LambdaResultConstraint::Fixed(result) | LambdaResultConstraint::Bounded(result) => {
                result
            }
            LambdaResultConstraint::Open
            | LambdaResultConstraint::CallOwned
            | LambdaResultConstraint::Hinted(_) => Ty::Unit,
        };
        let actual = Ty::fun_with_shape(declared.to_vec(), result, 0, false, suspend);
        let expected = Ty::fun_with_shape(expected_values.to_vec(), result, 0, false, suspend);
        if let Some(report) = self.argument_mismatch_message(expected, actual) {
            self.diags.report_error(span, report);
        }
    }

    /// A lambda passed where a SAM is expected, whose function arity is not the method's.
    /// The mismatch is the function type; the interface type is not a second expected type.
    pub(super) fn sam_function_arity_explains_mismatch(
        &self,
        argument: ExprId,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        if !matches!(self.file.expr(argument), Expr::Lambda { .. }) {
            return false;
        }
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return false;
        };
        let TyKind::Fun(lambda) = actual.non_null().kind() else {
            return false;
        };
        !lambda.params.is_empty() && lambda.params.len() != sam.params.len()
    }

    /// `actual` is a function whose arity is not the SAM method of `expected`.
    pub(super) fn function_against_sam_of_different_arity(&self, expected: Ty, actual: Ty) -> bool {
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return false;
        };
        let TyKind::Fun(function) = actual.non_null().kind() else {
            return false;
        };
        !function.params.is_empty() && function.params.len() != sam.params.len()
    }

    /// Report the function-type mismatch for a lambda whose arity is not the SAM method.
    /// The interface type is not a second expected type. Returning true means the mismatch
    /// is this call's argument diagnostic, so a later "none applicable" list must not replace it.
    pub(super) fn report_function_against_sam_arity(
        &mut self,
        expected: Ty,
        actual: Ty,
        span: Span,
    ) -> bool {
        if !self.function_against_sam_of_different_arity(expected, actual) {
            return false;
        }
        if self.diags.diags.iter().any(|diagnostic| {
            diagnostic.span == span
                && diagnostic.name == Some(crate::diag::names::ARGUMENT_TYPE_MISMATCH)
        }) {
            return true;
        }
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return false;
        };
        let expected_function = Ty::fun_with_shape(
            sam.params.clone(),
            sam.ret,
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        );
        if let Some(report) = self.argument_mismatch_message(expected_function, actual.non_null()) {
            self.diags.report_error(span, report);
        }
        true
    }

    fn sam_parameter_accepts(&self, sam_parameter: Ty, lambda_parameter: Ty) -> bool {
        let source = self.fed_source();
        let oracle = crate::symbol_resolver::SourceOracle(&source);
        crate::assignable::is_assignable(
            &crate::assignable::TyCtx::new(),
            &oracle,
            sam_parameter,
            lambda_parameter,
        )
    }
}
