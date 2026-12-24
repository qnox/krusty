//! Lambdas with a written parameter that names no type and that no callee gives a function shape.
//!
//! Such a parameter cannot be inferred: it carries the error type rather than a guessed `Any`, and
//! the lambda is reported once the whole file is checked, if no later recheck under a selected
//! shape replaced its analysis. Standing alone it needs an explicit type; as the argument of a
//! bare callee type variable the call owes that variable's report as well.

use super::*;

/// The lambdas whose latest analysis found no shape for a written parameter, the lambdas a
/// selected call committed as their arguments, and the call and type variable each unshaped
/// argument was bound to as a bare parameter of its callee.
#[derive(Default)]
pub(super) struct UnshapedLambdas {
    lambdas: crate::fx_hash::HashMap<ExprId, LambdaShapeCoverage>,
    arguments: crate::fx_hash::HashSet<ExprId>,
    formals: crate::fx_hash::HashMap<ExprId, (ExprId, String)>,
    /// Lambda arguments whose declared parameter returns a bare type variable: the call's
    /// inference gives that variable the body's own type, so the body is never committed to a
    /// declared non-null result.
    inferred_results: crate::fx_hash::HashSet<ExprId>,
}

/// How much of a lambda's parameter list the function shape it was analysed under gave types to.
#[derive(Clone, Copy)]
pub(super) enum LambdaShapeCoverage {
    /// A standalone literal: no shape at all.
    Standalone,
    /// A shape typing the first this many parameters.
    Shaped(usize),
}

/// The type of a written lambda parameter that names none: the error type where nothing can
/// infer it, `Any` for an anonymous or implicit one.
pub(super) fn untyped_ty(uninferrable: &[bool], index: usize) -> Ty {
    if uninferrable.get(index).copied().unwrap_or(false) {
        Ty::Error
    } else {
        Ty::obj("kotlin/Any")
    }
}

/// The type of the lambda parameter at `index`: its shape's type, or [`untyped_ty`] past the shape.
pub(super) fn shaped_parameter_ty(shape: &[Ty], uninferrable: &[bool], index: usize) -> Ty {
    shape
        .get(index)
        .copied()
        .unwrap_or_else(|| untyped_ty(uninferrable, index))
}

/// Each argument of a selected call with the index of the signature parameter it fills.
pub(super) fn argument_signature_parameters(
    selected: &crate::libraries::FunctionInfo,
    args: &[ExprId],
    argument_names: Option<&[Option<String>]>,
    trailing_lambda: bool,
) -> Option<Vec<(usize, ExprId)>> {
    let signature = selected.generic_sig.as_ref()?;
    let context_count = selected.context_count.min(selected.callable.params.len());
    let value_signature = selected.call_sig.suffix(context_count);
    let argument_parameters = call_argument_parameter_indices(
        args.len(),
        signature.params.len().saturating_sub(context_count),
        argument_names,
        trailing_lambda,
        &value_signature,
    )?;
    Some(
        argument_parameters
            .into_iter()
            .zip(args.iter().copied())
            .map(|(parameter, argument)| (context_count + parameter, argument))
            .collect(),
    )
}

/// How a lambda argument stands to the selected parameter it fills.
pub(super) struct LambdaParameterBinding {
    pub(super) call: ExprId,
    pub(super) argument: ExprId,
    /// The argument's type from its probe, and the parameter's type the selection expects.
    pub(super) probed_actual: Ty,
    pub(super) expected: Ty,
    /// This argument's parameter as declared (its element type for a vararg).
    pub(super) declared: Ty,
}

impl Checker<'_> {
    /// The written parameters of `lambda` that name no type, by position: the ones a callee must
    /// give a type to, or that nothing can.
    pub(super) fn untyped_named_lambda_parameters(&self, lambda: ExprId) -> Vec<bool> {
        let Expr::Lambda { params, .. } = self.file.expr(lambda) else {
            return Vec::new();
        };
        let declared = self.file.lambda_param_types.get(&lambda.0);
        let roles = self.file.lambda_parameter_roles.get(&lambda.0);
        (0..params.len())
            .map(|index| {
                let explicitly_typed = declared
                    .and_then(|types| types.get(index))
                    .is_some_and(Option::is_some);
                let named = roles
                    .and_then(|roles| roles.get(index))
                    .is_none_or(|role| *role == LambdaParameterRole::Named);
                named && !explicitly_typed
            })
            .collect()
    }

    /// The written parameters of `lambda` that name no type and that a shape covering
    /// `coverage` of its parameter list leaves without one.
    fn uncovered_lambda_parameters(
        &self,
        lambda: ExprId,
        coverage: LambdaShapeCoverage,
    ) -> Vec<bool> {
        let mut uninferrable = self.untyped_named_lambda_parameters(lambda);
        if let LambdaShapeCoverage::Shaped(shaped) = coverage {
            for flag in uninferrable.iter_mut().take(shaped) {
                *flag = false;
            }
        }
        uninferrable
    }

    /// Report each written parameter of `lambda` that names no type and has none to infer from:
    /// as a call argument or under a function shape something could have given it one; standing
    /// alone it never had one.
    pub(super) fn report_uninferrable_lambda_parameters(
        &mut self,
        lambda: ExprId,
        as_argument: bool,
        coverage: LambdaShapeCoverage,
    ) {
        let Expr::Lambda { params, .. } = self.file.expr(lambda) else {
            return;
        };
        let uninferrable = self.uncovered_lambda_parameters(lambda, coverage);
        let as_argument = as_argument || matches!(coverage, LambdaShapeCoverage::Shaped(_));
        let lambda_span = self.span(lambda);
        let spans = self.file.lambda_param_spans.get(&lambda.0);
        for (index, parameter) in params.iter().enumerate() {
            if !uninferrable[index] {
                continue;
            }
            let span = spans
                .and_then(|spans| spans.get(index))
                .copied()
                .unwrap_or(lambda_span);
            let message = if as_argument {
                format!(
                    "cannot infer type for value parameter '{parameter}'. Specify it explicitly."
                )
            } else {
                "an explicit type is required on a value parameter.".to_string()
            };
            self.diags.error_with_identity(
                span,
                DiagnosticIdentity::UninferrableLambdaParameter {
                    lambda: lambda_span,
                    parameter: index,
                },
                message,
            );
        }
    }

    /// Report the lambdas whose analysis found no function shape for a written parameter and
    /// which no later recheck under a selected shape replaced: a probe's guess is not a
    /// diagnostic, so this runs once the whole file is checked.
    pub(super) fn report_unshaped_lambda_parameters(&mut self) {
        let mut lambdas = std::mem::take(&mut self.unshaped_lambdas.lambdas)
            .into_iter()
            .collect::<Vec<_>>();
        lambdas.sort_by_key(|(lambda, _)| lambda.0);
        for (lambda, coverage) in lambdas {
            let still_unshaped = matches!(
                self.expr_types[lambda.0 as usize].kind(),
                TyKind::Fun(signature) if signature.params.iter().any(|parameter| parameter.mentions_error())
            );
            if still_unshaped {
                if let Some((call, formal)) = self.unshaped_lambdas.formals.remove(&lambda) {
                    self.diags.error(
                        self.call_callee_name_span(call),
                        format!(
                            "cannot infer type for type parameter '{formal}'. Specify it explicitly."
                        ),
                    );
                }
                let as_argument = self.unshaped_lambdas.arguments.contains(&lambda);
                self.report_uninferrable_lambda_parameters(lambda, as_argument, coverage);
            }
        }
    }

    /// [`Self::note_unshaped_lambda`] for a standalone lambda literal, which has no shape.
    pub(super) fn note_standalone_lambda(&mut self, lambda: ExprId) -> Vec<bool> {
        self.note_unshaped_lambda(lambda, LambdaShapeCoverage::Standalone)
    }

    /// [`Self::note_unshaped_lambda`] for a lambda checked under a shape typing `shaped`
    /// parameters.
    pub(super) fn note_shaped_lambda(&mut self, lambda: ExprId, shaped: usize) -> Vec<bool> {
        self.note_unshaped_lambda(lambda, LambdaShapeCoverage::Shaped(shaped))
    }

    /// Analyse `lambda` under a shape covering `coverage` of its parameter list and note it
    /// unshaped if a written parameter that names no type lies beyond that shape: the lambda is
    /// reported at the end of the file, if no later analysis under a shape replaced this one.
    /// Returns those parameters by position.
    pub(super) fn note_unshaped_lambda(
        &mut self,
        lambda: ExprId,
        coverage: LambdaShapeCoverage,
    ) -> Vec<bool> {
        let uninferrable = self.uncovered_lambda_parameters(lambda, coverage);
        if uninferrable.contains(&true) {
            self.unshaped_lambdas.lambdas.insert(lambda, coverage);
        } else {
            self.unshaped_lambdas.lambdas.remove(&lambda);
        }
        uninferrable
    }

    /// Record that a selected call committed `argument` to its parameter `declared` (the element
    /// type for a vararg). A lambda that stays unshaped is then reported as an argument its callee
    /// could not shape, and, when `declared` is a bare type variable of the callee that no explicit
    /// type argument gives, the call owes that variable's report as well.
    pub(super) fn record_committed_lambda_argument(
        &mut self,
        call: ExprId,
        argument: ExprId,
        declared: Ty,
    ) {
        if !matches!(self.file.expr(argument), Expr::Lambda { .. }) {
            return;
        }
        self.unshaped_lambdas.arguments.insert(argument);
        if !self.unshaped_lambdas.lambdas.contains_key(&argument)
            || self.file.call_type_args.contains_key(&call.0)
        {
            return;
        }
        if let TyKind::TyParam(formal, _) | TyKind::Var(formal, _) = declared.kind() {
            let name = crate::types::type_parameter_source_name(formal.as_str());
            self.unshaped_lambdas
                .formals
                .insert(argument, (call, name.to_string()));
        }
    }

    /// Note, before the body is checked, that a lambda argument's declared parameter returns a
    /// bare type variable of the callee.
    pub(super) fn record_inferred_lambda_result(&mut self, argument: ExprId, declared: Ty) {
        if !matches!(self.file.expr(argument), Expr::Lambda { .. }) {
            return;
        }
        if let TyKind::Fun(signature) = declared.non_null().kind() {
            if matches!(signature.ret.kind(), TyKind::TyParam(..) | TyKind::Var(..)) {
                self.unshaped_lambdas.inferred_results.insert(argument);
            }
        }
    }

    /// Whether the lambda argument's declared parameter returns a type variable the call infers.
    pub(super) fn lambda_result_is_inferred(&self, argument: ExprId) -> bool {
        self.unshaped_lambdas.inferred_results.contains(&argument)
    }

    /// The declared parameter of a lambda argument whose selection left it no function shape. A
    /// lambda with a written parameter that names no type is probed without a shape, so its
    /// parameters carry the error type. When the selected parameter is a bare type variable and
    /// the selection bound it to exactly that probe, nothing else constrained the variable: the
    /// lambda is analysed as a standalone literal under the variable's own bound, and the call owes
    /// the variable's report. A shape another constraint supplied (the receiver's arguments, the
    /// expected type, another argument) names its parameters, so the selection never equals the
    /// probe.
    pub(super) fn lambda_bound_only_the_callee_variable(
        &mut self,
        binding: &LambdaParameterBinding,
    ) -> Option<Ty> {
        let LambdaParameterBinding {
            call,
            argument,
            probed_actual,
            expected,
            declared,
        } = *binding;
        let probe_left_a_parameter_untyped = matches!(
            probed_actual.kind(),
            TyKind::Fun(signature) if signature.params.iter().any(|parameter| parameter.mentions_error())
        );
        if !matches!(self.file.expr(argument), Expr::Lambda { .. })
            || !self
                .untyped_named_lambda_parameters(argument)
                .contains(&true)
            || !probe_left_a_parameter_untyped
            || expected != probed_actual
            || self.file.call_type_args.contains_key(&call.0)
            || !matches!(declared.kind(), TyKind::TyParam(..) | TyKind::Var(..))
        {
            return None;
        }
        // The probe analysed the lambda under no real shape; that analysis is void, so the
        // unshaped path owes it again.
        self.expr_lowers.remove(&argument);
        Some(declared)
    }
}
