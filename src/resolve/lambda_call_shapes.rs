//! Lambda call-shape derivation over a candidate family.
//!
//! Before a call's lambdas have types, each candidate that can take the already typed arguments
//! supplies the parameter, receiver and expected function types its lambdas would be checked
//! against. Selecting the callable is left to call resolution once the lambdas are checked.

use super::member_extension_selection::MemberExtensionLambdaShape;
use super::*;
use crate::types::TyKind;

/// The function shape a lambda takes from a projected function classifier (`Function1<*, *>`):
/// each parameter is what the projection admits as input and the result is what it reads back,
/// so a star parameter is `Nothing` and a star result is its upper bound, as kotlinc types them.
pub(super) fn projected_function_shape(function: Ty) -> Ty {
    let TyKind::Fun(signature) = function.kind() else {
        return function;
    };
    signature.with_components(
        signature
            .params
            .iter()
            .map(|parameter| parameter.projection_write_ty())
            .collect(),
        signature.ret.projection_read_ty(),
    )
}

/// The signature a lambda is checked against: it reads its inputs and result through the function
/// type's projection, so a star input is `Nothing` and a star result its bound, however the
/// expected type reached the lambda.
pub(super) fn projected_lambda_signature(
    signature: &'static crate::types::FnSig,
) -> &'static crate::types::FnSig {
    let function = signature.with_components(signature.params.clone(), signature.ret);
    match projected_function_shape(function).kind() {
        TyKind::Fun(projected) => projected,
        _ => signature,
    }
}

/// A star expected for a value is a function type's star result: a value is assignable to what
/// that star reads as, its bound.
pub(super) fn star_expectation_as_bound(expected: Ty) -> Ty {
    match expected.kind() {
        TyKind::StarProjection(bound) => bound,
        _ => expected,
    }
}

/// A call whose lambda arguments are not typed yet, as a lambda's shape is derived from it.
#[derive(Clone, Copy)]
pub(super) struct UntypedLambdaCall<'a> {
    pub(super) args: &'a [ExprId],
    /// Argument types known before any lambda is checked; `None` for a lambda.
    pub(super) partial: &'a [Option<Ty>],
    pub(super) arg_names: Option<&'a [Option<String>]>,
    pub(super) trailing_lambda: bool,
    pub(super) type_args: &'a [Ty],
    /// The type the call's result is expected to have.
    pub(super) expected: Option<Ty>,
}

/// What a known call's generic signature already binds before its arguments are checked.
#[derive(Default)]
pub(super) struct KnownCallGenericBindings {
    pub(super) bindings: crate::symbol_resolver::GSigBinds,
    /// Formals bound only by a projected (`out`/`in`) occurrence of the expected result.
    pub(super) projected_result_formals: crate::fx_hash::HashSet<crate::types::TyParamName>,
    /// Formals bound by the expected result alone, with no argument evidence.
    pub(super) expected_only_formals: Vec<crate::types::TyParamName>,
}

pub(super) struct KnownCallGenericInputs<'a> {
    pub(super) call: ExprId,
    pub(super) args: &'a [ExprId],
    pub(super) call_fn_name: Option<&'a str>,
    pub(super) expected: Option<Ty>,
    pub(super) adapted_outer: Option<crate::symbol_resolver::GSigBinds>,
    pub(super) known_sig: Option<&'a super::callable_signature::Signature>,
    pub(super) known_call_shape: Option<&'a super::ContextualCallShape>,
    pub(super) known_argument_parameters: Option<&'a [usize]>,
    pub(super) toplevel_partial: Option<&'a [Option<Ty>]>,
}

impl Checker<'_> {
    /// Project an explicitly declared Kotlin function classifier (`FunctionN<P..., R>`) onto the
    /// exact callable shape published by its semantic provider. Callable objects remain nominal:
    /// only classifiers whose declaration says they represent a function type are normalized.
    /// A nullable classifier (`FunctionN<P..., R>?`) projects onto the nullable function type.
    pub(super) fn declared_function_semantic_type(&self, ty: Ty) -> Ty {
        // A function or SAM value is written through a capture by what its lower bound admits
        // (`Container<in Element>.add({})` takes an `Element`).
        if let TyKind::Captured(_, bounds) = ty.non_null().kind() {
            let written = bounds.lower;
            if written.non_null().is_fun() || self.semantic_sam_signature(written).is_some() {
                return self.declared_function_semantic_type(ty.rewrap_nullability(written));
            }
        }
        let nominal = ty.non_null();
        if matches!(nominal.kind(), TyKind::Fun(_)) {
            // A provider that decoded `Function1<*, *>` (a classfile or klib signature, or a
            // typealias expansion) already published the function shape with its projections.
            return ty.rewrap_nullability(projected_function_shape(nominal));
        }
        let Some(internal) = nominal.kotlin_class_internal() else {
            return ty;
        };
        let source = self.fed_source();
        if !source
            .classifier(internal)
            .is_some_and(|classifier| classifier.represents_function_type())
        {
            return ty;
        }
        self.stable_classifier_callable_signatures(nominal)
            .into_iter()
            .next()
            .map(|function| ty.rewrap_nullability(projected_function_shape(function)))
            .unwrap_or(ty)
    }

    /// The function shape a lambda argument takes from its parameter's type. A parameter typed by
    /// the callee's own still open variable (`fun <A : (Int) -> Unit> take(x: A)`) offers the
    /// variable's declared function bound, as kotlinc shapes a postponed lambda from the
    /// variable's upper constraints; a written function classifier is its function type.
    pub(super) fn lambda_parameter_shape(&self, scope: &CheckerScope<'_>, parameter: Ty) -> Ty {
        let shape = match parameter.non_null().kind() {
            TyKind::TyParam(_, bound) if !Self::type_is_lexically_fixed(scope, parameter) => {
                parameter.rewrap_nullability(bound)
            }
            _ => parameter,
        };
        self.declared_function_semantic_type(shape)
    }

    /// A lambda argument's shape before a candidate supplies its function type. Written
    /// parameters, or an explicit `->` with none, fix the arity. A lambda that omits its parameter
    /// list has no arity of its own: it fits `() -> R` and, with an implicit `it`, any
    /// one-parameter function type, so it probes as the error type. Whether the body spells `it`
    /// does not decide the arity.
    pub(super) fn lambda_probe_ty(&self, arg: ExprId) -> Option<Ty> {
        match self.file.expr(arg) {
            Expr::Lambda { params, .. }
                if !params.is_empty() || self.lambda_declares_its_parameters(arg) =>
            {
                Some(Ty::fun(vec![Ty::Error; params.len()], Ty::Error))
            }
            Expr::Lambda { .. } => Some(Ty::Error),
            _ => None,
        }
    }

    /// A lambda that selection saw only by its written arity, now bound to a parameter that gives
    /// it no function or SAM shape: it still owes its one analysis, as a standalone literal. That
    /// parameter is a classifier, or a type variable inference left open whose bound has no such
    /// shape; kotlinc then gives the lambda its natural function type, which infers the variable.
    pub(super) fn lambda_awaits_unshaped_analysis(&self, expression: ExprId, expected: Ty) -> bool {
        let target = match expected.non_null().kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => bound,
            _ => expected,
        };
        matches!(self.file.expr(expression), Expr::Lambda { .. })
            && !matches!(
                self.expr_lowers.get(&expression),
                Some(ExprLowering::Lambda(_))
            )
            && matches!(
                self.declared_function_semantic_type(target)
                    .non_null()
                    .kind(),
                TyKind::Obj(..) | TyKind::Unit | TyKind::Intersection(_)
            )
            && self.semantic_sam_signature(target.non_null()).is_none()
    }

    /// Whether a lambda literal's own syntax fixes its function shape: it writes every parameter
    /// type, so its natural function type is evidence for the callee's variables before
    /// selection. Not so for an anonymous function, which kotlinc checks against the expected
    /// function type, nor when the parameter's shape carries a receiver or context parameters that
    /// written value-parameter types do not supply; the lambda then stays postponed for the
    /// selected parameter. `expected` is the parameter's function shape, when it has one.
    pub(super) fn lambda_syntax_fixes_function_shape(
        &self,
        argument: ExprId,
        expected: Option<Ty>,
    ) -> bool {
        matches!(self.file.expr(argument), Expr::Lambda { .. })
            && !self.file.anon_fun_lambdas.contains(&argument.0)
            && !self.lambda_parameters_are_contextual(argument)
            && !expected.is_some_and(|shape| {
                matches!(shape.kind(), TyKind::Fun(function)
                    if function.has_receiver || function.context_count > 0)
            })
    }

    /// Whether a lambda argument of `call` is inlined by an inline-only overload of its
    /// top-level family: the shared argument mapper admits the call's arguments against that
    /// overload's parameters, and one of them is function-shaped. An unrelated inline-only overload
    /// of the same name (`listOf()`) is no evidence for `listOf({ x: Int -> x })`.
    pub(super) fn family_inlines_lambda_arguments(
        &self,
        family: &crate::libraries::FunctionSet,
        call: ExprId,
        args: &[ExprId],
    ) -> bool {
        let names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        args.iter()
            .any(|&argument| matches!(self.file.expr(argument), Expr::Lambda { .. }))
            && family.top_level().any(|overload| {
                let parameters = overload.value_params();
                overload.flags.inline.must_inline()
                    && map_call_sig_args_with_trailing(
                        args,
                        names,
                        parameters.len(),
                        &overload.call_sig,
                        trailing_lambda,
                    )
                    .is_ok()
                    && parameters
                        .iter()
                        .any(|&parameter| self.functional_parameter_shape(parameter).is_some())
            })
    }

    /// Collect an argument's symbolic result before overload selection without finalizing whether
    /// a result-only type variable is uninferrable. The selected parameter immediately rechecks the
    /// argument and exclusively owns that diagnostic decision.
    pub(super) fn check_postponed_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Ty {
        // A lambda is analysed only under the shape its selected parameter gives it: before
        // selection its body has no parameters to bind, so it contributes just its written arity.
        if let Some(probe) = self.lambda_probe_ty(expression) {
            return probe;
        }
        if self.postponed_context_sensitive_name(expression).is_some() {
            return Ty::Error;
        }
        self.check_unshaped_argument(scope, expression, None)
    }

    /// Whether `expression` is written as an argument of a call. Such a call's result may still be
    /// completed by the enclosing call's parameter, so a lambda that waits for its own call's
    /// variable is left to that completion instead of fixing the variable here.
    pub(super) fn is_call_argument(&self, expression: ExprId) -> bool {
        self.call_argument_expressions
            .get_or_init(|| {
                let mut arguments = crate::fx_hash::HashSet::default();
                for expression in &self.file.expr_arena {
                    match expression {
                        Expr::Call { args, .. } => {
                            arguments.extend(args.iter().map(|argument| argument.0));
                        }
                        Expr::SafeCall { args, .. } => {
                            arguments.extend(args.iter().flatten().map(|argument| argument.0));
                        }
                        _ => {}
                    }
                }
                arguments
            })
            .contains(&expression.0)
    }

    /// A lambda whose selected member parameter gives it no function or SAM shape (a bare callee
    /// type variable) is analysed before inference, so its natural function type infers that
    /// variable: `Holder().id { 42 }` is `T = () -> Int`, as kotlinc infers it.
    pub(super) fn unshaped_member_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        selected_parameters: Option<&[Option<Ty>]>,
        (index, argument): (usize, ExprId),
        implicit_label: Option<&str>,
    ) -> Option<Ty> {
        // A call that is itself an argument may still be completed by the enclosing parameter.
        if self.is_call_argument(call) {
            return None;
        }
        let expected = selected_parameters?.get(index).copied().flatten()?;
        self.lambda_awaits_unshaped_analysis(argument, expected)
            .then(|| self.check_unshaped_argument(scope, argument, implicit_label))
    }

    /// An extension call's lambda whose selected parameter is a bare type variable that nothing
    /// has fixed: neither an explicit type argument, the receiver, nor an instantiated callable
    /// expectation. The parameters are the declared ones, so the shape's fixed bindings apply first.
    pub(super) fn unshaped_extension_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        shape: Option<&crate::symbol_resolver::LambdaCallShape>,
        (index, argument): (usize, ExprId),
        implicit_label: Option<&str>,
    ) -> Option<Ty> {
        let shape = shape?;
        if shape
            .expected_types
            .as_ref()
            .is_some_and(|types| types.get(index).is_some_and(Option::is_some))
        {
            return None;
        }
        let selected = shape
            .argument_parameters
            .iter()
            .map(|&parameter| unfixed_parameter(parameter, &shape.fixed_input_bindings))
            .collect::<Vec<_>>();
        self.unshaped_member_argument(
            scope,
            call,
            Some(&selected),
            (index, argument),
            implicit_label,
        )
    }

    /// An argument checked once its selected parameter is known to give it no function shape: a
    /// lambda is then analysed as a standalone literal, so it declares no implicit `it` and has its
    /// natural function type. It still takes the call's implicit return label
    /// (`yield { return@yield x }`), as every lambda argument does.
    pub(super) fn check_unshaped_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        implicit_label: Option<&str>,
    ) -> Ty {
        self.postponed_argument_depth += 1;
        let ty = match self.file.expr(expression).clone() {
            Expr::Lambda { params, body } => {
                self.expr_inner_lambda(scope, expression, None, params, body, implicit_label)
            }
            _ => self.expr(scope, expression),
        };
        self.postponed_argument_depth -= 1;
        ty
    }

    /// Whether a lambda literal's parameter list is written, so it never gets an implicit `it`:
    /// `{ x -> }`, `{ -> }`, or an anonymous function `fun() {}`.
    fn lambda_declares_its_parameters(&self, lambda: ExprId) -> bool {
        self.file.lambda_explicit_arrows.contains(&lambda.0)
            || self.file.anon_fun_lambdas.contains(&lambda.0)
    }

    /// Whether `lambda`, written for `expected`, takes an input mentioning `formal` without
    /// annotating its type. A receiver or context input is never annotated.
    fn lambda_takes_unannotated_input(
        &self,
        lambda: ExprId,
        expected: &crate::types::FnSig,
        formal: &crate::types::TyParamName,
    ) -> bool {
        if !matches!(self.file.expr(lambda), Expr::Lambda { .. }) {
            return false;
        }
        let implicit = expected.context_count + usize::from(expected.has_receiver);
        let annotations = self.file.lambda_param_types.get(&lambda.0);
        expected.params.iter().enumerate().any(|(index, &input)| {
            ty_mentions_param(input, std::slice::from_ref(formal))
                && index.checked_sub(implicit).is_none_or(|value| {
                    annotations
                        .and_then(|written| written.get(value))
                        .is_none_or(Option::is_none)
                })
        })
    }

    /// Select a provider family's functional argument expectations before checking its bodies.
    pub(super) fn provider_member_lambda_expectations(
        &self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        family: ProviderMemberFamily,
        name: &str,
        args_and_partial: (&[ExprId], &[Option<Ty>]),
        type_args: &[Ty],
    ) -> Option<ProviderLambdaShape> {
        let (args, partial) = args_and_partial;
        let ProviderMemberFamily {
            result_constraint,
            receiver,
            members,
        } = family;
        // This resolver exists only to postpone and shape lambda syntax. Ordinary arguments are
        // already typed in `partial`; re-entering provider overload selection for them is both
        // semantically pointless and quadratic on generated call-heavy sources.
        if !args.iter().any(|&argument| {
            matches!(self.file.expr(argument), Expr::CallableRef { .. })
                || self.file.yields_lambda_literal(argument)
        }) {
            return None;
        }
        let arg_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);

        // A functional argument remains postponed until a candidate supplies its declaration shape.
        // Reuse the semantic slot mapper and partial-applicability predicate for every source form;
        // positional calls need the same boundary as named/default/trailing-lambda calls, otherwise
        // a callable reference is checked expectation-free before its provider member is selected.
        let slot_mapped = members
            .into_iter()
            .filter_map(|candidate| {
                let parameter_count = candidate.semantic_params().len();
                let argument_parameters = call_argument_parameter_indices(
                    args.len(),
                    parameter_count,
                    arg_names,
                    trailing_lambda,
                    &candidate.call_sig,
                )?;
                Some((candidate, argument_parameters))
            })
            .collect::<Vec<_>>();
        let applicable = slot_mapped
            .iter()
            .filter(|(candidate, argument_parameters)| {
                let whole_array =
                    named_whole_array_varargs(argument_parameters, arg_names, &candidate.call_sig);
                self.lambda_overload_partially_applicable(
                    scope,
                    candidate,
                    None,
                    (args, partial),
                    (argument_parameters, &whole_array),
                    ExplicitTypeArgumentProbe {
                        arguments: type_args,
                        bounds: ExplicitTypeArgumentBounds::Enforced,
                    },
                )
            })
            .cloned()
            .collect::<Vec<_>>();
        // When no candidate accepts the call's functional arguments, kotlinc still reports against
        // the one candidate that maps every argument, and analyzes those arguments against its
        // parameters: `take(B::g)` names the misfit reference, not the call. That shape is offered
        // as not accepted; only the caller knows whether another source accepts the call first.
        let accepted = !applicable.is_empty();
        let mut mapped = match (accepted, slot_mapped.len()) {
            (true, _) => applicable,
            (false, 1) => slot_mapped,
            (false, _) => return None,
        };
        // Member precedence is semantic receiver distance, not provider iteration order. Drop
        // inherited candidates when a nearer declaration is applicable before deciding whether
        // the postponed call is genuinely ambiguous.
        if let Some(nearest) = mapped
            .iter()
            .map(|(candidate, _)| candidate.receiver_rank)
            .min()
        {
            mapped.retain(|(candidate, _)| candidate.receiver_rank == nearest);
        }
        // Several candidates can still map the call while its lambdas are untyped. Choose among
        // them with the selector the call finally commits through, its lambdas postponed, so a
        // lambda is shaped by exactly the overload that resolution selects: kotlinc's postponed
        // argument selection, including its preference for a candidate that needs no SAM
        // conversion. A tie declines the expectation rather than leaking provider order.
        let selected = match mapped.as_slice() {
            [] => return None,
            [_] => 0,
            // `+EagerLambdaAnalysis` analyzes a lambda before the candidates are compared, so
            // several applicable candidates leave it unshaped here; eager analysis narrows the
            // family from the lambda's own result.
            _ if self.file.language.eager_lambda_analysis => return None,
            _ => {
                let arg_tys = partial
                    .iter()
                    .map(|ty| ty.unwrap_or(Ty::Error))
                    .collect::<Vec<_>>();
                let selection = self.select_callable_candidate(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys: &arg_tys,
                    },
                    type_args,
                    receiver,
                    result_constraint,
                    mapped
                        .iter()
                        .map(|(candidate, _)| candidate.clone())
                        .collect::<Vec<_>>(),
                );
                let selected = selection
                    .and_then(CallableCandidateSelection::available)
                    .and_then(|selected| selected.candidate_index);
                crate::trace_compiler!(
                    "provider_lambda",
                    "call={call:?} name={name} mapped_candidates={} selected={selected:?}",
                    mapped.len(),
                );
                selected?
            }
        };
        let (candidate, argument_parameters) = mapped.get(selected)?;
        crate::trace_compiler!(
            "provider_lambda",
            "call={call:?} name={name} candidate={} params={:?} map={argument_parameters:?} marks={:?}",
            candidate.callable.name,
            candidate.semantic_params(),
            candidate.call_sig.lambda_receiver_params,
        );
        let semantic = candidate.semantic_signature();
        let mut bounded_formals = Vec::new();
        let mut binds = self.mapped_generic_call_bindings(
            candidate,
            None,
            (args, partial),
            argument_parameters,
            &named_whole_array_varargs(argument_parameters, arg_names, &candidate.call_sig),
            type_args,
        );
        if let Some(expected) = result_constraint.expected() {
            let inferred = self
                .contextual_lambda_result_bindings(
                    &result_constraint.signature(&semantic),
                    expected,
                )
                .ok()?;
            // Result context completes open variables; explicit, receiver and ordinary-argument
            // bindings remain authoritative and final applicability checks their compatibility.
            // A variable only this bound solved stays open to the lambdas that produce it: the
            // expected type is an upper constraint on it, not its value.
            bounded_formals =
                super::lambda_returns::merge_expected_result_bindings(&mut binds, None, inferred);
        }
        let is_packed = |index: usize, parameter| {
            is_packed_vararg_argument(
                candidate.call_sig.vararg_index,
                parameter,
                arg_names,
                index,
                self.file.is_spread_arg(args[index]),
            )
        };
        let references = super::lambda_expectation::MemberReferenceShape::from_member(
            &semantic,
            &binds,
            argument_parameters,
            is_packed,
            self.file,
            args,
        );
        let expectations: Vec<_> = argument_parameters
            .iter()
            .copied()
            .enumerate()
            .map(|(source_index, parameter_index)| {
                if !matches!(
                    self.file.expr(args[source_index]),
                    Expr::Lambda { .. } | Expr::CallableRef { .. }
                ) && !self.file.yields_lambda_literal(args[source_index])
                {
                    return None;
                }
                let parameter = *semantic.params.get(parameter_index)?;
                let declared = candidate
                    .source_inputs
                    .as_ref()
                    .and_then(|inputs| inputs.signature.params.get(parameter_index))
                    .copied()
                    .unwrap_or(parameter);
                let packed = is_packed_vararg_argument(
                    candidate.call_sig.vararg_index,
                    parameter_index,
                    arg_names,
                    source_index,
                    self.file.is_spread_arg(args[source_index]),
                );
                let specialized = crate::symbol_resolver::ty_subst_keep_unbound(parameter, &binds);
                let param = packed_vararg_element(specialized, packed);
                let param = if matches!(self.file.expr(args[source_index]), Expr::Lambda { .. })
                    && !param.non_null().is_fun()
                {
                    crate::symbol_resolver::callback_parameter_type(
                        packed_vararg_element(declared, packed),
                        param,
                    )
                } else {
                    param
                };
                let mut expectation = functional_argument_expectation(
                    self.libraries,
                    &self.fed_source(),
                    &candidate.call_sig,
                    candidate.flags.inline.can_inline(),
                    parameter_index,
                    param,
                    Some(&semantic),
                )?;
                expectation.result_bounded = matches!(
                    packed_vararg_element(declared, packed).non_null().kind(),
                    TyKind::Fun(function) if crate::types::ty_mentions_param(function.ret, &bounded_formals)
                );
                Some(expectation)
            })
            .collect();
        let selected_parameters = argument_parameters
            .iter()
            .copied()
            .enumerate()
            .map(|(source_index, parameter_index)| {
                matches!(self.file.expr(args[source_index]), Expr::Lambda { .. })
                    .then(|| semantic.params.get(parameter_index).copied())
                    .flatten()
                    .and_then(|param| unfixed_parameter(param, &binds))
            })
            .collect();
        crate::trace_compiler!(
            "provider_lambda",
            "call={call:?} name={name} expectations={expectations:?}",
        );
        // An expectation whose parameter count cannot fit the lambda AS WRITTEN is not an
        // expectation for this call, whichever caller asked. A destructuring parameter is ONE
        // written parameter: the parser gives it a single synthetic name and destructures it in the
        // body.
        self.member_expectations_fit_written_lambdas(args, &expectations)
            .then_some(ProviderLambdaShape {
                expectations,
                selected_parameters,
                references,
                accepted,
            })
    }

    // Lambda call-SHAPE derivation over the resolver's candidate family. Candidate inventory is
    // intentionally separate from overload selection: the lambda slots do not have types yet, so
    // selecting a callable here would be circular. Final call resolution consumes the checked
    // arguments through the ordinary resolver seam.

    /// Parameter types for the lambda argument of a call selected by lambda return type
    /// (`Iterable<T>.sumOf { … }`), read from the selected overload family.
    pub(super) fn lambda_return_overload_param_types(
        &self,
        receiver: Ty,
        name: &str,
    ) -> Option<Vec<Ty>> {
        let src = self.fed_source();
        let mro = crate::symbol_resolver::ReceiverMro::new(&src, receiver);
        self.resolver()
            .top_level_candidates(name)
            .iter()
            .filter(|o| {
                o.is_extension()
                    && o.semantic_receiver()
                        .is_none_or(|dr| mro.rank(&src, dr).is_some())
            })
            .find_map(|o| {
                let semantic = o.semantic_signature();
                let mut binds = crate::types::TyParamBindings::default();
                if let Some(recv_sig) = semantic.receiver {
                    crate::symbol_resolver::unify_ty(recv_sig, receiver, &mut binds);
                }
                semantic
                    .params
                    .first()
                    .map(|selector| {
                        crate::symbol_resolver::function_input_types(
                            &self.fed_source(),
                            *selector,
                            &binds,
                        )
                    })
                    .filter(|params| !params.is_empty())
            })
    }

    pub(super) fn lambda_overload_partially_applicable(
        &self,
        scope: &CheckerScope<'_>,
        overload: &crate::libraries::FunctionInfo,
        receiver: Option<Ty>,
        args_and_partial: (&[ExprId], &[Option<Ty>]),
        argument_slots: (&[usize], &[bool]),
        type_arguments: ExplicitTypeArgumentProbe<'_>,
    ) -> bool {
        let (args, arg_tys) = args_and_partial;
        let (argument_map, whole_array_varargs) = argument_slots;
        let type_args = type_arguments.arguments;
        let explicit_bounds = type_arguments.bounds;
        let semantic = overload.semantic_signature();
        if !semantic.admits_explicit_type_arguments(type_args.len()) {
            return false;
        }
        // A spread may already be typed as its element (`*xs: String`) or may still carry the
        // array (`*xs: Array<String>`), depending on when contextual typing ran. Whole-array
        // vararg syntax always contributes its element constraints to overload applicability.
        let normalized_arg_tys = argument_map
            .iter()
            .zip(arg_tys)
            .enumerate()
            .map(|(argument, (&parameter, actual))| {
                actual.map(|actual| {
                    if overload.call_sig.vararg_index == Some(parameter)
                        && whole_array_varargs.get(argument).copied().unwrap_or(false)
                    {
                        actual.non_null().array_read_elem().unwrap_or(actual)
                    } else {
                        actual
                    }
                })
            })
            .collect::<Vec<_>>();
        let argument_shapes = argument_map
            .iter()
            .zip(&normalized_arg_tys)
            .enumerate()
            .map(|(argument, (&parameter, actual))| {
                let declared = semantic.params.get(parameter).copied()?;
                if overload.call_sig.vararg_index == Some(parameter) {
                    let whole_array = whole_array_varargs.get(argument).copied().unwrap_or(false);
                    if let Some(element) = declared.array_read_elem() {
                        if whole_array {
                            return Some(element);
                        }
                        if actual.is_some_and(|actual| {
                            !crate::assignable::is_assignable(
                                &crate::assignable::TyCtx::new(),
                                self,
                                actual,
                                declared,
                            )
                        }) {
                            return Some(element);
                        }
                        // An untyped lambda packed into the vararg has no `actual` yet. Its
                        // declaration element may still be a bare formal (`vararg elements: T`),
                        // which becomes a function type only after explicit/earlier bindings are
                        // applied. Preserve the element shape here and let the binding step below
                        // decide callable-ness; using the array shape makes every multi-element
                        // `listOf<Receiver.() -> Unit> { ... }` lambda type receiver-less.
                        if actual.is_none()
                            && args.get(argument).is_some_and(|argument| {
                                matches!(self.file.expr(*argument), Expr::Lambda { .. })
                            })
                        {
                            return Some(element);
                        }
                    }
                }
                Some(declared)
            })
            .collect::<Option<Vec<_>>>();
        let generic = argument_shapes.as_ref().map(|argument_shapes| {
            let bindings = self.mapped_generic_call_bindings(
                overload,
                receiver,
                (args, arg_tys),
                argument_map,
                whole_array_varargs,
                type_args,
            );
            let params = argument_shapes
                .iter()
                .map(|&parameter_shape| {
                    crate::symbol_resolver::ty_subst(parameter_shape, &bindings)
                })
                .collect::<Vec<_>>();
            (params, bindings)
        });
        let unbound_formals = generic
            .as_ref()
            .map(|(_, bindings)| {
                semantic
                    .formals
                    .iter()
                    .filter(|formal| !bindings.contains_key((*formal).as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if explicit_bounds == ExplicitTypeArgumentBounds::Enforced
            && generic.as_ref().is_some_and(|(_, bindings)| {
                // This is the pre-lambda applicability probe. A bound that still depends on an
                // unbound callable formal is completed by the postponed lambda result, so it cannot
                // eliminate this overload yet. Final selection validates the complete signature.
                let mut partial_signature = semantic.clone().into_owned();
                for bounds in &mut partial_signature.formal_bounds {
                    bounds.retain(|bound| !ty_mentions_param(*bound, &unbound_formals));
                }
                !crate::symbol_resolver::generic_bindings_satisfy_bounds(
                    &partial_signature,
                    bindings,
                    |actual, bound| self.generic_bound_admits(actual, bound),
                )
            })
        {
            return false;
        }
        let generic_params = generic.as_ref().map(|(params, _)| params);
        let callable_params = overload.semantic_params();
        argument_map
            .iter()
            .enumerate()
            .zip(&normalized_arg_tys)
            .all(|((argument, &parameter), actual)| {
                let declared = argument_shapes
                    .as_ref()
                    .and_then(|params| params.get(argument))
                    .copied()
                    .or_else(|| callable_params.get(parameter).copied());
                let expected = generic_params
                    .and_then(|params| params.get(argument))
                    .copied()
                    .or(declared);
                match *actual {
                    None => {
                        let Some(&argument_expr) = args.get(argument) else {
                            return true;
                        };
                        let Expr::Lambda { params, .. } = self.file.expr(argument_expr) else {
                            return self.postponed_callable_reference_fits(
                                scope,
                                argument_expr,
                                expected,
                                declared.map(|declared| (declared, unbound_formals.as_slice())),
                            );
                        };
                        let Some(expected) = expected else {
                            return false;
                        };
                        if let TyKind::Fun(signature) = expected.non_null().kind() {
                            // A receiver-less anonymous function may spell an extension
                            // function's receiver as its first ordinary parameter:
                            // `fun(it) { it.member() }` adapts to `R.() -> Unit`. A lambda arrow
                            // under that expectation still has zero value parameters. Use the
                            // syntax-aware shared rule here so shaping and selected commitment
                            // agree on the same callable arity.
                            if self.file.anon_fun_lambdas.contains(&argument_expr.0) {
                                return self.contextual_lambda_accepts_function_shape(
                                    argument_expr,
                                    signature,
                                );
                            }
                        }
                        // kotlinc's arity rule for an unchecked lambda: the DECLARED (post-desugar)
                        // parameter count must equal the expected shape's value-parameter count —
                        // `{ (k, v) -> }` is ONE destructured parameter, so it is not pertinent to a
                        // two-parameter function/SAM shape, while a lambda with no declared
                        // parameters still fits arity 0/1 (implicit `it`). Context and receiver
                        // slots are not value parameters a lambda arrow declares.
                        let expected_arity =
                            crate::symbol_resolver::function_shape(&self.fed_source(), expected)
                                .and_then(|shape| match shape.kind() {
                                    TyKind::Fun(signature) => Some(signature.value_arity()),
                                    _ => None,
                                });
                        match expected_arity {
                            Some(arity) => {
                                if params.is_empty() {
                                    arity <= 1
                                } else {
                                    let named_contexts = self
                                        .file
                                        .anon_fun_context_count
                                        .get(&argument_expr.0)
                                        .copied()
                                        .unwrap_or(0)
                                        as usize;
                                    params.len() == arity + named_contexts
                                }
                            }
                            None => expected.is_erased_top(),
                        }
                    }
                    Some(actual) => {
                        // This predicate only keeps candidates alive while postponed lambdas are
                        // shaped. Real overload inference owns type-variable constraint merging;
                        // rejecting a generic shape here would duplicate that selector and cannot
                        // model variance/LUB constraints (`Sink<Int>`, `Sink<String>`, `Sink<Long>`).
                        if let Some(declared) = declared
                            .filter(|declared| ty_mentions_param(*declared, &semantic.formals))
                        {
                            return self.postponed_argument_fits(
                                declared,
                                actual,
                                &semantic.formals,
                            );
                        }
                        expected.is_some_and(|expected| {
                            crate::assignable::is_assignable(
                                &crate::assignable::TyCtx::new(),
                                self,
                                actual,
                                expected,
                            ) || args.get(argument).is_some_and(|&argument| {
                                super::call_applicability::integer_argument_adapts(
                                    self,
                                    argument,
                                    expected,
                                    actual,
                                    overload
                                        .call_sig
                                        .implicit_integer_coercion
                                        .get(parameter)
                                        .copied()
                                        .unwrap_or(false),
                                )
                            })
                        })
                    }
                }
            })
    }

    /// A postponed callable reference is candidate evidence once the candidate supplies a concrete
    /// function shape, exactly as in overload ranking: `replaceFirstChar` has `(Char) -> Char` and
    /// `(Char) -> CharSequence` overloads, and `Char::uppercase` adapts only to the second. The same
    /// applies to a receiver-less overloaded reference such as `::shout`. Shaping the reference
    /// under an overload it cannot fit types it against the wrong expectation and reports a
    /// reference the selected overload resolves. Any other argument, or a shape that still mentions
    /// a currently unbound callee formal, constrains nothing here. That fact is read from the
    /// declared shape before substitution can erase the formal to its upper bound.
    pub(super) fn postponed_callable_reference_fits(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Option<Ty>,
        declared_with_unbound_formals: Option<(Ty, &[crate::types::TyParamName])>,
    ) -> bool {
        let Expr::CallableRef { receiver, name } = self.file.expr(argument) else {
            return true;
        };
        let Some(expected) =
            expected.map(|expected| self.declared_function_semantic_type(expected))
        else {
            return true;
        };
        let TyKind::Fun(expected_function) = expected.non_null().kind() else {
            return true;
        };
        // A shape that still mentions an unbound callee formal fixes no parameter or result type
        // yet. A reference to a class constructor still decides how many values it accepts, so it
        // is probed against the declared shape, whose open formals the shared reference mapper
        // reads as inputs constrained only by their bounds (`::ClassA` cannot fit `(T1) -> R`).
        // The expectation may already have erased a formal to its bound, hence the declared shape.
        // Any other reference stays postponed until the call supplies its types.
        let unbound = declared_with_unbound_formals.filter(|(declared, formals)| {
            !formals.is_empty() && ty_mentions_param(*declared, formals)
        });
        if let Some((declared, _)) = unbound {
            if receiver.is_some() {
                return true;
            }
            let TyKind::Fun(declared_function) = self
                .declared_function_semantic_type(declared)
                .non_null()
                .kind()
            else {
                return true;
            };
            return self
                .constructor_reference_adapts_to(scope, name, declared_function)
                .unwrap_or(true);
        }
        if expected.mentions_ty_param() {
            return true;
        }
        receiver.map_or_else(
            || {
                self.callable_reference_adapts_to(scope, argument, expected)
                    || self
                        .constructor_reference_adapts_to(scope, name, expected_function)
                        .unwrap_or(false)
            },
            |receiver| {
                self.receiver_qualified_callable_reference_adapts_to(
                    scope,
                    receiver,
                    name,
                    expected_function,
                )
                .unwrap_or(true)
            },
        )
    }

    pub(super) fn lambda_shape_for_overload(
        &self,
        overload: &crate::libraries::FunctionInfo,
        receiver: Option<Ty>,
        args_and_partial: (&[ExprId], &[Option<Ty>]),
        mapped_arguments: (&[usize], &[bool]),
        type_args: &[Ty],
        result_constraint: CallResultConstraint,
    ) -> Option<crate::symbol_resolver::LambdaCallShape> {
        let (args, arg_tys) = args_and_partial;
        let (argument_map, whole_array_varargs) = mapped_arguments;
        let mut shape = crate::symbol_resolver::LambdaCallShape::default();
        let semantic = overload.semantic_signature();
        let result_semantic = result_constraint.signature(&semantic);
        let argument_parameters = argument_map
            .iter()
            .enumerate()
            .map(|(argument, &parameter)| {
                let declared = semantic.params.get(parameter).copied()?;
                let whole_array = whole_array_varargs.get(argument).copied().unwrap_or(false)
                    || args
                        .get(argument)
                        .is_some_and(|argument| self.file.is_spread_arg(*argument));
                let packed = is_packed_vararg_argument(
                    overload.call_sig.vararg_index,
                    parameter,
                    None,
                    argument,
                    whole_array,
                );
                Some(packed_vararg_element(declared, packed))
            })
            .collect::<Option<Vec<_>>>()?;
        shape.generic_formals = semantic.formals.clone();
        shape.argument_parameters = argument_parameters.clone();
        // A lambda written for a functional-interface parameter is shaped by that interface's single
        // abstract method, exactly as one written for the equivalent function type: its inputs,
        // its result and, for a method with an extension receiver, the receiver the lambda's body
        // sees as `this`.
        let argument_parameters = argument_parameters
            .into_iter()
            .enumerate()
            .map(|(argument, parameter)| {
                let written_lambda = args
                    .get(argument)
                    .is_some_and(|&written| matches!(self.file.expr(written), Expr::Lambda { .. }));
                if !written_lambda || parameter.non_null().is_fun() {
                    return parameter;
                }
                self.functional_parameter_shape(parameter)
                    .unwrap_or(parameter)
            })
            .collect::<Vec<_>>();
        let mut binds = crate::symbol_resolver::seeded_gsig_binds(&semantic, type_args);
        let mut fixed_expectation_formals = semantic
            .formals
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                type_args
                    .get(*index)
                    .is_some_and(|argument| *argument != Ty::Error)
            })
            .map(|(_, formal)| formal)
            .cloned()
            .collect::<crate::fx_hash::HashSet<_>>();
        if let (Some(receiver), Some(receiver_sig)) = (receiver, semantic.receiver) {
            crate::symbol_resolver::unify_ty_from_symbols(
                &self.fed_source(),
                receiver_sig,
                receiver,
                &mut binds,
            );
            // A receiver contributes constraints, not necessarily equalities. For
            // `(() -> Nothing).recover { "OK" }`, the receiver only establishes the lower bound
            // `R :> Nothing`; pre-typing the second lambda as `() -> Nothing` would make overload
            // shaping perform final inference. Conversely, `MutableMap<K, V>` is invariant, so its
            // applied `V` is fixed and may contextually type `getOrPut { ArrayList() }`.
            //
            // Ask assignability instead of duplicating variance traversal: if replacing one inferred
            // formal by its broad declared bound still admits the actual receiver, that binding can
            // widen and is not an expected lambda-return type yet.
            for (index, formal) in semantic.formals.iter().enumerate() {
                if fixed_expectation_formals.contains(formal)
                    || !binds.contains_key(formal.as_str())
                {
                    continue;
                }
                let broad = semantic
                    .formal_bounds
                    .get(index)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                let mut trial = binds.clone();
                trial.insert(crate::types::TyParamName::new(formal), broad);
                let widened_receiver =
                    crate::symbol_resolver::ty_subst_keep_unbound(receiver_sig, &trial);
                let widened_receiver = self.declared_function_semantic_type(widened_receiver);
                let widens = self.receiver_is_assignable(receiver, widened_receiver);
                crate::trace_compiler!(
                    "expected_call",
                    "receiver lambda constraint formal={formal:?} binding={:?} broad={broad:?} receiver={receiver:?} declared={receiver_sig:?} widened={widened_receiver:?} widens={widens}",
                    binds.get(formal.as_str()),
                );
                if !widens {
                    fixed_expectation_formals.insert(*formal);
                }
            }
        }
        // A receiver binding that remains widenable in a covariant shell can still become fixed
        // contextual input for the lambda. `Flow<out Int>.flatMap((Int) -> Flow<Int>)` supplies
        // `Int` as the literal's parameter type; that input is not inferred from the lambda body,
        // and therefore also fixes occurrences of the same formal in its expected result. A
        // result-only formal (`recover { "OK" }` with `() -> R`) remains deliberately unfixed.
        for (argument, actual) in arg_tys.iter().enumerate() {
            if actual.is_some() {
                continue;
            }
            let Some(TyKind::Fun(function)) = argument_parameters
                .get(argument)
                .map(|ty| ty.non_null())
                .map(Ty::kind)
            else {
                continue;
            };
            for formal in &semantic.formals {
                if binds.contains_key(formal.as_str())
                    && function
                        .params
                        .iter()
                        .copied()
                        .any(|input| ty_mentions_param(input, std::slice::from_ref(formal)))
                {
                    fixed_expectation_formals.insert(*formal);
                }
            }
        }
        shape.fixed_input_bindings = binds
            .iter()
            .filter(|(formal, _)| fixed_expectation_formals.contains(*formal))
            .map(|(formal, actual)| (*formal, *actual))
            .collect();
        let mut expectation_binds = binds.clone();
        expectation_binds.retain(|formal, _| {
            !semantic.formals.iter().any(|declared| declared == formal)
                || fixed_expectation_formals.contains(formal)
        });
        let mut expected_only_formals = Vec::new();
        if let Some(expected) = result_constraint.expected() {
            let contextual = self
                .contextual_lambda_result_bindings(&result_semantic, expected)
                .ok()?;
            let evidence = self.mapped_generic_call_bindings(
                overload,
                receiver,
                (args, arg_tys),
                argument_map,
                whole_array_varargs,
                type_args,
            );
            for (formal, actual) in self.expected_result_bindings(
                &result_semantic,
                evidence.clone(),
                (Some(argument_map), args),
                contextual,
            ) {
                if !fixed_expectation_formals.contains(&formal) {
                    if !evidence.contains_key(formal.as_str()) {
                        expected_only_formals.push(formal);
                    }
                    binds.insert(formal, actual);
                    expectation_binds.insert(formal, actual);
                    fixed_expectation_formals.insert(formal);
                    // Nothing but the call's expected type solved it: it bounds the variable from
                    // above, and a lambda producing it keeps its own result type.
                    shape.expected_only_formals.push(formal);
                }
            }
        }
        let fixed_before_argument_merge = expectation_binds.clone();
        self.merge_mapped_generic_argument_bindings(
            overload,
            receiver,
            super::generic_call_bindings::MappedGenericArguments {
                args,
                arg_tys,
                argument_map,
                named_whole_array_varargs: whole_array_varargs,
            },
            type_args,
            &mut binds,
        );
        // Written arguments contribute lower constraints, but an explicit type argument,
        // invariant receiver equality, or contextual result equality is already fixed. In
        // particular, `foldl(0) { e: Int, acc: Long -> ... }` under an expected `Long` must adapt
        // the integer literal to `Long`; joining the provisional `Int` with fixed `A = Long` into
        // `Any` would type the lambda's `acc` as `Any` before final overload selection.
        for formal in &fixed_expectation_formals {
            if let Some(&fixed) = fixed_before_argument_merge.get(formal.as_str()) {
                binds.insert(crate::types::TyParamName::new(formal), fixed);
            }
        }
        for (&parameter, actual) in argument_map.iter().zip(arg_tys) {
            if actual.is_some() {
                let Some(parameter) = semantic.params.get(parameter) else {
                    continue;
                };
                for formal in &semantic.formals {
                    if binds.contains_key(formal.as_str())
                        && crate::symbol_resolver::formal_variance_in_type(
                            &self.fed_source(),
                            *parameter,
                            formal,
                        ) == Some(crate::types::TypeVariance::Invariant)
                    {
                        fixed_expectation_formals.insert(*formal);
                        shape.expected_only_formals.retain(|only| only != formal);
                    }
                }
            }
        }
        // A lambda that needs an input only the value arguments bind has it fixed before the
        // lambda is analyzed; left open, the analysis would solve it from the body alone. A
        // parameter the lambda annotates contributes a constraint instead, which may widen it.
        for ((&argument, &argument_parameter), actual) in
            args.iter().zip(&argument_parameters).zip(arg_tys)
        {
            let (None, TyKind::Fun(function)) = (actual, argument_parameter.non_null().kind())
            else {
                continue;
            };
            for formal in &semantic.formals {
                if !self.lambda_takes_unannotated_input(argument, function, formal) {
                    continue;
                }
                if let Some(&binding) = binds.get(formal.as_str()) {
                    fixed_expectation_formals.insert(*formal);
                    shape
                        .fixed_input_bindings
                        .entry(crate::types::TyParamName::new(formal))
                        .or_insert(binding);
                }
            }
        }
        expectation_binds.extend(fixed_expectation_formals.iter().filter_map(|formal| {
            binds
                .get(formal.as_str())
                .map(|binding| (crate::types::TyParamName::from(formal), *binding))
        }));
        let param_types = argument_parameters
            .iter()
            .zip(argument_map)
            .map(|(&argument_parameter, &parameter)| {
                Some(argument_parameter)
                    .map(|parameter| {
                        crate::symbol_resolver::lambda_input_types(
                            &self.fed_source(),
                            parameter,
                            &binds,
                        )
                    })
                    .filter(|types| !types.is_empty())
                    .unwrap_or_else(|| {
                        overload
                            .call_sig
                            .lambda_param_types
                            .get(parameter)
                            .into_iter()
                            .flatten()
                            .map(|ty| {
                                crate::symbol_resolver::instantiate_slot(
                                    &self.fed_source(),
                                    Some(&semantic),
                                    *ty,
                                    &binds,
                                    crate::symbol_resolver::TypePosition::Out,
                                    crate::symbol_resolver::UnboundSpecialization::UseUpperBound,
                                )
                            })
                            .collect()
                    })
            })
            .collect::<Vec<_>>();
        let expected_types = argument_parameters
            .iter()
            .map(|&argument_parameter| {
                Some(argument_parameter)
                    .map(|parameter| {
                        let wrapper = match parameter.kind() {
                            TyKind::Nullable(_) => Some(Ty::nullable as fn(Ty) -> Ty),
                            TyKind::PlatformNullable(_) => {
                                Some(Ty::platform_nullable as fn(Ty) -> Ty)
                            }
                            TyKind::MutabilityFlexible(_) => {
                                Some(Ty::mutability_flexible as fn(Ty) -> Ty)
                            }
                            _ => None,
                        };
                        let TyKind::Fun(function) = parameter.non_null().kind() else {
                            return crate::symbol_resolver::ty_subst_keep_unbound(
                                parameter,
                                &expectation_binds,
                            );
                        };
                        // Receiver and ordinary-argument constraints already determine the callable
                        // INPUT shape used to select a reference (`List<Int>.map(::Boxed)` expects an
                        // `Int`, not the declaration's still-symbolic `T`). A covariant receiver may
                        // leave the callable RESULT widenable, so substitute that position only from
                        // the bindings proven fixed above (`(() -> Nothing).recover { "OK" }`).
                        let callable = function.with_components(
                            function
                                .params
                                .iter()
                                .map(|parameter| {
                                    crate::symbol_resolver::ty_subst_keep_unbound(
                                        *parameter, &binds,
                                    )
                                })
                                .collect(),
                            crate::symbol_resolver::ty_subst_keep_unbound(
                                function.ret,
                                &expectation_binds,
                            ),
                        );
                        wrapper.map_or(callable, |wrap| wrap(callable))
                    })
                    // A still-symbolic result (`(String) -> R`) is already an authoritative
                    // callable shape: its input selects the reference/lambda overload, while the
                    // checked expression supplies the remaining `R` constraint. Dropping the whole
                    // expectation until every formal was bound made receiver calls type callable
                    // references without context and then fail before ordinary overload inference.
                    .filter(|parameter| parameter.non_null().is_fun())
            })
            .collect::<Vec<_>>();
        let fixed_expected_types = expected_types
            .iter()
            .enumerate()
            .map(|(argument, expected)| {
                (*expected).filter(|parameter| {
                    let TyKind::Fun(function) = parameter.non_null().kind() else {
                        return false;
                    };
                    let declared_return = argument_parameters.get(argument).and_then(|parameter| {
                        match parameter.non_null().kind() {
                            TyKind::Fun(function) => Some(function.ret),
                            _ => None,
                        }
                    });
                    let result_formals = semantic
                        .formals
                        .iter()
                        .filter(|formal| {
                            declared_return.is_some_and(|declared_return| {
                                ty_mentions_param(declared_return, std::slice::from_ref(*formal))
                            })
                        })
                        .collect::<Vec<_>>();
                    // A fixed *callee formal* is authoritative contextual information (explicit
                    // type arguments, invariant receiver evidence, or the call's expected result).
                    // A concrete return baked into one overload is not: the lambda body must still
                    // participate in choosing among `sumOf`-style overloads with identical inputs.
                    !result_formals.is_empty()
                        && result_formals
                            .into_iter()
                            .all(|formal| fixed_expectation_formals.contains(formal))
                        && !ty_mentions_param(function.ret, &semantic.formals)
                })
            })
            .collect::<Vec<_>>();
        let bounded_results = fixed_expected_types
            .iter()
            .enumerate()
            .map(|(argument, fixed)| {
                let declared_return = argument_parameters.get(argument).and_then(|parameter| {
                    match parameter.non_null().kind() {
                        TyKind::Fun(function) => Some(function.ret),
                        _ => None,
                    }
                });
                fixed.is_some()
                    && declared_return.is_some_and(|declared_return| {
                        let mentioned = semantic.formals.iter().filter(|formal| {
                            ty_mentions_param(declared_return, std::slice::from_ref(*formal))
                        });
                        mentioned
                            .clone()
                            .all(|formal| expected_only_formals.contains(formal))
                            && mentioned.count() > 0
                    })
            })
            .collect::<Vec<_>>();
        // Presence of a function-typed parameter is the expectation. Its input list may legitimately
        // be empty (`() -> T`); using `!parameters.is_empty()` erased that distinction and caused a
        // selected zero-argument inline lambda to be checked as an unlabelled standalone closure.
        if argument_map
            .iter()
            .zip(arg_tys)
            .enumerate()
            .any(|(argument, (_, actual))| {
                actual.is_none()
                    && argument_parameters
                        .get(argument)
                        .copied()
                        .map(|ty| crate::symbol_resolver::ty_subst_keep_unbound(ty, &binds))
                        // A generic parameter can become a function type only after receiver or
                        // earlier-argument constraints are applied (`MyList<T>.add(T)` on a
                        // `MyList<(Int) -> Int>`). Callable-ness belongs to that instantiated
                        // semantic parameter, not to the declaration's bare `T` node.
                        .is_some_and(|ty| ty.non_null().is_fun())
            })
        {
            shape.param_types = Some(param_types);
            shape.expected_types = Some(expected_types);
            shape.fixed_expected_types = Some(fixed_expected_types);
            shape.bounded_results = Some(bounded_results);
        }
        // The parameter's own function TYPE (already substituted into `param_types`) carries the
        // receiver's type ARGUMENTS (`Config<T>.() -> Unit` with `T` bound by this call) and the
        // context-parameter count. The call sig's per-parameter lists are the weaker fallback: a
        // callable with no generic signature records only the receiver's CLASS, so preferring it
        // would shape the lambda against a raw `Config` and lose the binding.
        //
        // A `Ty::Fun` whose `has_receiver` is set is the structured form of the same metadata fact
        // carried by `lambda_receiver_params`.
        let instantiated_function = |argument: usize| {
            shape
                .expected_types
                .as_ref()
                .and_then(|types| types.get(argument))
                .copied()
                .flatten()
                .or_else(|| {
                    argument_parameters.get(argument).copied().map(|parameter| {
                        crate::symbol_resolver::ty_subst_keep_unbound(parameter, &binds)
                    })
                })
                .and_then(|parameter| match parameter.non_null().kind() {
                    TyKind::Fun(function) => Some(function),
                    _ => None,
                })
        };
        let declared_context_count = |argument: usize, parameter: usize| {
            instantiated_function(argument).map_or_else(
                || {
                    overload
                        .call_sig
                        .lambda_context_counts
                        .get(parameter)
                        .copied()
                        .unwrap_or_default()
                },
                |function| function.context_count,
            )
        };
        let receivers = argument_map
            .iter()
            .enumerate()
            .map(|(argument, &parameter)| {
                let instantiated_function = instantiated_function(argument);
                let receiver_fun_param = overload
                    .call_sig
                    .lambda_receiver_params
                    .get(parameter)
                    .copied()
                    .unwrap_or(false)
                    || instantiated_function.is_some_and(|function| function.has_receiver);
                receiver_fun_param
                    .then(|| {
                        let context_count = declared_context_count(argument, parameter);
                        instantiated_function
                            .and_then(|function| {
                                function.params.get(function.context_count).copied()
                            })
                            .or_else(|| {
                                shape
                                    .param_types
                                    .as_ref()
                                    .and_then(|types| types.get(argument))
                                    .and_then(|types| types.get(context_count))
                                    .copied()
                            })
                    })
                    .flatten()
                    .or_else(|| {
                        overload
                            .call_sig
                            .lambda_receivers
                            .get(parameter)
                            .copied()
                            .flatten()
                            .map(|receiver| crate::symbol_resolver::ty_subst(receiver, &binds))
                    })
            })
            .collect::<Vec<_>>();
        shape.receivers = Some(receivers);
        shape.context_counts = Some(
            argument_map
                .iter()
                .enumerate()
                .map(|(argument, &parameter)| declared_context_count(argument, parameter))
                .collect(),
        );
        shape.boxes_captures = Some(
            argument_map
                .iter()
                .map(|&parameter| {
                    crate::types::InlineParameterModifier::parameter_boxes_captures(
                        &overload.call_sig.inline_modifiers,
                        parameter,
                    )
                })
                .collect(),
        );
        shape.inline = overload.flags.inline.can_inline();
        crate::trace_compiler!(
            "lambda_shape",
            "callable={} type_args={type_args:?} params={:?} argument_map={argument_map:?} receiver_marks={:?} receiver_types={:?} shape={shape:?}",
            overload.callable.name,
            semantic.params,
            overload.call_sig.lambda_receiver_params,
            overload.call_sig.lambda_receivers,
        );
        (shape.param_types.is_some()
            || shape
                .expected_types
                .as_ref()
                .is_some_and(|items| items.iter().any(Option::is_some))
            || shape
                .receivers
                .as_ref()
                .is_some_and(|items| items.iter().any(Option::is_some))
            || shape
                .context_counts
                .as_ref()
                .is_some_and(|items| items.iter().any(|count| *count > 0))
            || shape
                .boxes_captures
                .as_ref()
                .is_some_and(|items| items.iter().any(Option::is_some)))
        .then_some(shape)
    }

    /// The type a postponed generic producer argument takes under the expected result of the call
    /// it feeds, for a parameter that is a bare formal: `mutableMapOf()` against an upper bound
    /// `Map<K, V>` is a `MutableMap<K, V>`, the producer's own classifier at the bound's arguments.
    pub(super) fn postponed_producer_evidence(
        &self,
        signature: &crate::libraries::GenericSig,
        parameter_indices: &[usize],
        args: &[ExprId],
        contextual: &crate::symbol_resolver::GSigBinds,
    ) -> crate::symbol_resolver::GSigBinds {
        let mut evidence = crate::symbol_resolver::GSigBinds::default();
        for (&parameter, &argument) in parameter_indices.iter().zip(args) {
            let Some(TyKind::TyParam(formal, _)) = signature
                .params
                .get(parameter)
                .map(|declared| declared.non_null().kind())
            else {
                continue;
            };
            let Some(&upper) = contextual.get(formal.as_str()) else {
                continue;
            };
            let Some(producer) = self.unbound_contextual_result_signature(argument) else {
                continue;
            };
            let Some(producer_bindings) =
                crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                    &self.fed_source(),
                    &producer,
                    upper,
                    |actual, bound| self.receiver_is_assignable(actual, bound),
                )
            else {
                continue;
            };
            let produced = crate::types::ty_subst(producer.ret, &producer_bindings);
            if !produced.mentions_ty_param() {
                evidence.entry(formal).or_insert(produced);
            }
        }
        evidence
    }

    /// The formals the already-typed value arguments bind in a known signature; an argument spread
    /// or passed as a whole array to the vararg parameter binds the array type.
    pub(super) fn known_signature_argument_bindings(
        &self,
        signature: &crate::libraries::GenericSig,
        partial: &[Option<Ty>],
        vararg_index: Option<usize>,
        (parameter_indices, args): (Option<&[usize]>, &[ExprId]),
    ) -> crate::symbol_resolver::GSigBinds {
        crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            signature,
            partial.iter().enumerate().filter_map(|(argument, actual)| {
                let actual = (*actual)?;
                let parameter = parameter_indices
                    .and_then(|parameters| parameters.get(argument))
                    .copied()
                    .unwrap_or(argument);
                let whole_array = vararg_index == Some(parameter)
                    && args.get(argument).is_some_and(|expression| {
                        self.file.is_spread_arg(*expression)
                            || self.resolved_whole_array_vararg_args.contains(expression)
                    });
                Some((parameter, actual, whole_array))
            }),
            vararg_index,
        )
    }

    /// The formals bound by the value arguments typed so far (`partial`, at `indices` into the
    /// signature's parameters) in a signature the symbol source declares.
    pub(super) fn partial_argument_evidence(
        &self,
        signature: &crate::libraries::GenericSig,
        (indices, partial): (&[usize], &[Option<Ty>]),
        vararg_index: Option<usize>,
    ) -> crate::symbol_resolver::GSigBinds {
        crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            signature,
            indices
                .iter()
                .zip(partial)
                .filter_map(|(&parameter, actual)| Some((parameter, (*actual)?, false))),
            vararg_index,
        )
    }

    /// The bindings the expected result gives the formals of a call, each kept at the type its
    /// value argument already proves (`evidence`, plus postponed producers) when that satisfies the
    /// expected upper bound.
    pub(super) fn expected_result_bindings(
        &self,
        signature: &crate::libraries::GenericSig,
        mut evidence: crate::symbol_resolver::GSigBinds,
        (parameter_indices, args): (Option<&[usize]>, &[ExprId]),
        contextual: crate::symbol_resolver::GSigBinds,
    ) -> crate::symbol_resolver::GSigBinds {
        let identity: Vec<usize> = (0..args.len()).collect();
        let parameter_indices = parameter_indices.unwrap_or(&identity);
        for (formal, proven) in
            self.postponed_producer_evidence(signature, parameter_indices, args, &contextual)
        {
            evidence.entry(formal).or_insert(proven);
        }
        let proven =
            self.result_upper_bounds_proven_by_arguments(signature, &evidence, &contextual);
        contextual
            .into_iter()
            .map(|(formal, actual)| {
                let actual = proven.get(formal.as_str()).copied().unwrap_or(actual);
                (formal, actual)
            })
            .collect()
    }

    /// A producer's own result shape (`MutableMap<K, V>` with `K` and `V` still open) specialized
    /// by the upper bound it must satisfy (`Map<String, Int>`): its arguments are those the bound
    /// forces through the producer's applied supertype.
    fn specialized_under_upper_bound(&self, produced: Ty, upper: Ty) -> Option<Ty> {
        let applied =
            crate::assignable::applied_supertype(self, produced.non_null(), upper.non_null())?;
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        for (&open, &fixed) in applied
            .non_null()
            .type_args()
            .iter()
            .zip(upper.non_null().type_args())
        {
            if let TyKind::TyParam(name, _) | TyKind::Var(name, _) = open.kind() {
                bindings.entry(name).or_insert(fixed);
            }
        }
        let specialized = crate::types::ty_subst(produced, &bindings);
        (!specialized.mentions_ty_param()).then_some(specialized)
    }

    /// The formals whose value arguments already prove a type under the expected result.
    ///
    /// A result occurrence that only produces the formal bounds it from above, so a proper
    /// argument type that satisfies the bound fixes the formal at its own type:
    /// `run(mutableMapOf<K, V>()) { it[k] = v }` expected as `Map<K, V>` still gives the lambda a
    /// `MutableMap`. An argument the bound does not admit, such as an integer literal that adapts
    /// to the expected type, leaves the expectation to decide.
    pub(super) fn result_upper_bounds_proven_by_arguments(
        &self,
        signature: &crate::libraries::GenericSig,
        evidence: &crate::symbol_resolver::GSigBinds,
        contextual: &crate::symbol_resolver::GSigBinds,
    ) -> crate::symbol_resolver::GSigBinds {
        let mut proven_bindings = crate::symbol_resolver::GSigBinds::default();
        for (formal, &upper) in contextual {
            // Only a value argument passed for the bare formal proves it; a binding the formal
            // gets through another formal's bound (`C : R`) leaves later lambda results free
            // to widen it.
            if !signature.params.iter().any(|declared| {
                matches!(declared.non_null().kind(), TyKind::TyParam(name, _) if name == *formal)
            }) {
                continue;
            }
            let Some(proven) = evidence.get(formal.as_str()).copied() else {
                continue;
            };
            let proven = if proven.mentions_ty_param() {
                self.specialized_under_upper_bound(proven, upper)
            } else {
                Some(proven)
            };
            let Some(proven) = proven else {
                continue;
            };
            // The bottom types (`Nothing`, `Nothing?`, the `null` literal) carry no classifier to keep.
            if proven.non_null() != Ty::Nothing
                && proven != Ty::Null
                && !proven.mentions_ty_param()
                && crate::symbol_resolver::formal_variance_in_type(
                    &self.fed_source(),
                    signature.ret,
                    formal.as_str(),
                ) == Some(crate::types::TypeVariance::Out)
                && self.receiver_is_assignable(proven, upper)
            {
                proven_bindings.insert(*formal, proven);
            }
        }
        proven_bindings
    }

    pub(super) fn contextual_lambda_result_bindings(
        &self,
        signature: &crate::libraries::GenericSig,
        expected: Ty,
    ) -> Result<crate::symbol_resolver::GSigBinds, String> {
        crate::trace_compiler!(
            "expected_call",
            "contextual lambda result declared={:?} expected={expected:?}",
            signature.ret,
        );
        let source = self.fed_source();
        let constrained = crate::symbol_resolver::expected_constrained_result_formals(
            &source, signature, expected,
        );
        let symbolic = crate::symbol_resolver::infer_generic_symbolic_return_constraints(
            &source,
            signature.ret,
            expected,
            &signature.formals,
        );
        if !symbolic.conflicting_formals.is_empty() {
            crate::trace_compiler!(
                "expected_call",
                "contextual lambda result conflicts={:?}",
                symbolic.conflicting_formals,
            );
            return Err(symbolic
                .conflicting_formals
                .iter()
                .next()
                .cloned()
                .unwrap_or_else(|| "?".to_string()));
        }
        let lambda_expectations = signature
            .params
            .iter()
            .map(|parameter| match parameter.non_null().kind() {
                TyKind::Fun(function) => Some((function.params.clone(), function.ret)),
                _ => self
                    .semantic_sam_signature(*parameter)
                    .map(|sam| (sam.params, sam.ret)),
            })
            .collect::<Vec<_>>();
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        for (formal, actual) in symbolic.bindings {
            if !constrained.contains(formal.as_str()) {
                continue;
            }
            let shapes_lambda_expectation =
                lambda_expectations
                    .iter()
                    .flatten()
                    .any(|(inputs, result)| {
                        ty_mentions_param(*result, &[formal.to_string()])
                            || inputs
                                .iter()
                                .any(|input| ty_mentions_param(*input, &[formal.to_string()]))
                    });
            if shapes_lambda_expectation {
                bindings.entry(formal).or_insert(actual);
            }
        }
        if let Some(inferred) = crate::symbol_resolver::infer_generic_return_bindings(
            signature,
            expected,
            |actual, bound| self.generic_bound_admits(actual, bound),
        ) {
            for (formal, actual) in inferred {
                if constrained.contains(formal.as_str())
                    && !symbolic.constrained_formals.contains(formal.as_str())
                {
                    bindings.entry(formal).or_insert(actual);
                }
            }
        }
        crate::trace_compiler!(
            "expected_call",
            "contextual lambda result bindings={bindings:?}",
        );
        Ok(bindings)
    }

    pub(super) fn known_call_generic_bindings(
        &mut self,
        scope: &CheckerScope<'_>,
        inputs: KnownCallGenericInputs<'_>,
    ) -> Result<KnownCallGenericBindings, ()> {
        if let Some(bindings) = inputs.adapted_outer {
            return Ok(KnownCallGenericBindings {
                bindings,
                ..KnownCallGenericBindings::default()
            });
        }
        let Some(generic) = inputs
            .known_sig
            .and_then(|signature| signature.generic_sig.as_ref())
        else {
            return Ok(KnownCallGenericBindings::default());
        };
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        if let Some(type_arguments) = self
            .file
            .call_type_args
            .get(&inputs.call.0)
            .map(|syntax| syntax.arguments.clone())
        {
            for (formal, argument) in generic.formals.iter().zip(type_arguments) {
                if argument.is_inference_placeholder() {
                    continue;
                }
                bindings.insert(
                    crate::types::TyParamName::new(formal),
                    self.type_ref_ty(scope, &argument),
                );
            }
        }
        let argument_inferred = inputs.toplevel_partial.map(|partial| {
            self.known_signature_argument_bindings(
                generic,
                partial,
                inputs
                    .known_sig
                    .and_then(|signature| signature.vararg_index),
                (inputs.known_argument_parameters, inputs.args),
            )
        });
        let mut projected_expected = crate::symbol_resolver::GSigBinds::default();
        let mut expected_only_formals = Vec::new();
        if let Some(expected) = inputs.expected {
            let result_bindings = match self.contextual_lambda_result_bindings(generic, expected) {
                Ok(bindings) => bindings,
                Err(formal) => {
                    self.report_contextual_result_inference_failure(
                        scope,
                        inputs.call,
                        inputs.args,
                        inputs.known_argument_parameters,
                        call_diagnostics::ContextualFormal {
                            signature: generic,
                            formal: &formal,
                        },
                        inputs.call_fn_name,
                    );
                    return Err(());
                }
            };
            let result_bindings = self.expected_result_bindings(
                generic,
                argument_inferred.clone().unwrap_or_default(),
                (inputs.known_argument_parameters, inputs.args),
                result_bindings,
            );
            let projected_formals = crate::symbol_resolver::projected_expected_result_formals(
                &self.fed_source(),
                generic,
                expected,
                &result_bindings,
            );
            let (projected, unprojected_bindings): (Vec<_>, Vec<_>) = result_bindings
                .into_iter()
                .partition(|(formal, _)| projected_formals.contains(formal.as_str()));
            projected_expected.extend(projected);
            expected_only_formals = super::lambda_returns::merge_expected_result_bindings(
                &mut bindings,
                argument_inferred.as_ref(),
                unprojected_bindings,
            );
        }
        if let Some(shape) = inputs.known_call_shape {
            for (parameter, actual) in shape
                .context_actual_types
                .iter()
                .enumerate()
                .filter_map(|(parameter, actual)| actual.map(|actual| (parameter, actual)))
            {
                crate::symbol_resolver::unify_ty(generic.params[parameter], actual, &mut bindings);
            }
        }
        for (formal, actual) in argument_inferred.into_iter().flatten() {
            bindings.entry(formal).or_insert(actual);
        }
        // Projected expected occurrences (`out`/`in`) bound a variable for lambdas when no value
        // argument has bound it yet, but remain soft so non-lambda generic calls stay postponed.
        let mut projected_result_formals = crate::fx_hash::HashSet::default();
        for (formal, actual) in projected_expected {
            if let std::collections::hash_map::Entry::Vacant(entry) = bindings.entry(formal) {
                entry.insert(actual);
                projected_result_formals.insert(formal);
            }
        }
        Ok(KnownCallGenericBindings {
            bindings,
            projected_result_formals,
            expected_only_formals,
        })
    }

    /// The lambda call shape of a receiver-less call: a top-level overload's, else, for a semantic
    /// `Type(args) { … }` factory, the companion's `operator fun invoke`, whose (suspend) receiver
    /// function type shapes the lambda the same way; without it the block types receiver-less and
    /// every member inside is unresolved. A lambda that declares no parameter types takes its
    /// inputs from the call's candidate; when applicable top-level candidates expect different
    /// inputs for it, kotlinc cannot analyze the lambda before choosing, and the call is ambiguous
    /// between those candidates (`Err`).
    pub(super) fn receiverless_lambda_shape(
        &mut self,
        lexical_scope: &CheckerScope<'_>,
        call_expr: ExprId,
        overloads: &[crate::libraries::FunctionInfo],
        name: &str,
        call: UntypedLambdaCall<'_>,
    ) -> Result<Option<crate::symbol_resolver::LambdaCallShape>, Vec<crate::libraries::FunctionInfo>>
    {
        // A bound on an explicit type argument is decided once. While another top-level overload
        // shares the call, the violation is applicability: that overload does not shape the
        // lambdas, and an empty applicable set stays empty. The only overload is the selected
        // call, so the violation is that call's own diagnostic and its lambdas are still shaped
        // (`pick<String> { v -> v.length }` against `(String) -> Int` beside the bound error).
        let only_overload = overloads
            .iter()
            .filter(|overload| overload.kind == crate::libraries::FnKind::TopLevel)
            .count()
            == 1;
        let explicit_bounds = if only_overload && fully_explicit_type_arguments(call.type_args) {
            ExplicitTypeArgumentBounds::Deferred
        } else {
            ExplicitTypeArgumentBounds::Enforced
        };
        let mut shaped = overloads
            .iter()
            .filter(|overload| overload.kind == crate::libraries::FnKind::TopLevel)
            .filter_map(|overload| {
                self.top_level_overload_lambda_shape(lexical_scope, overload, call, explicit_bounds)
                    .map(|shape| (overload, shape))
            })
            .collect::<Vec<_>>();
        // The nearest level with a candidate that shapes the lambda owns it; a farther level's
        // different inputs are no ambiguity (`foo { it }` beside an imported `foo((Int) -> _)`).
        crate::symbol_resolver::retain_nearest_scope_level(&mut shaped, |(overload, _)| {
            crate::symbol_resolver::scope_level(overload)
        });
        let Some((_, first)) = shaped.first() else {
            return Ok(self.companion_invoke_lambda_shape(
                lexical_scope,
                name,
                (call.args, call.partial),
                (call.arg_names, call.trailing_lambda),
                call.type_args,
                CallResultConstraint::direct(call.expected),
            ));
        };
        if shaped
            .iter()
            .any(|(_, other)| self.untyped_lambda_inputs_differ(call.args, first, other))
        {
            return Err(shaped
                .into_iter()
                .map(|(overload, _)| overload.clone())
                .collect());
        }
        // A tie the lambda's result refines (`@OverloadResolutionByLambdaReturnType`) is decided as
        // an extension call's is: the call's own selection leaves the tied candidates, and the
        // shared tie choice refines them by what the lambda produces.
        if shaped.len() > 1
            && shaped.iter().any(|(overload, _)| {
                crate::symbol_resolver::postponed_lambda_selection::refines_by_lambda_result(
                    overload,
                )
            })
        {
            let arg_tys = call
                .partial
                .iter()
                .zip(call.args)
                .map(|(ty, &argument)| match (ty, self.file.expr(argument)) {
                    (Some(ty), _) => *ty,
                    (None, Expr::Lambda { .. }) => Ty::Error,
                    (None, _) => Ty::Pending,
                })
                .collect::<Vec<_>>();
            let selection = self.select_callable_candidate(
                lexical_scope,
                CallArgs {
                    call: call_expr,
                    args: call.args,
                    arg_tys: &arg_tys,
                },
                call.type_args,
                None,
                CallResultConstraint::direct(call.expected),
                shaped
                    .iter()
                    .map(|(overload, _)| (*overload).clone())
                    .collect::<Vec<_>>(),
            );
            let positions = match selection {
                Some(
                    CallableCandidateSelection::Selected(selected)
                    | CallableCandidateSelection::MissingContext(selected),
                ) => selected.candidate_index.into_iter().collect::<Vec<_>>(),
                Some(CallableCandidateSelection::Ambiguous(_, positions)) => positions,
                None => Vec::new(),
            };
            let tied = positions
                .iter()
                .filter_map(|&position| shaped.get(position))
                .map(|(overload, shape)| (shape.clone(), *overload))
                .collect::<Vec<_>>();
            if let LambdaTieChoice::Refine { lambda, tied } =
                self.lambda_tie_choice(call.args, tied)
            {
                return Ok(self
                    .refined_lambda_tie_shape(
                        lexical_scope,
                        name,
                        (lambda, call.args[lambda]),
                        tied,
                    )
                    .selected());
            }
        }
        // While several overloads shape the lambdas, the first one's result is not the selected
        // callable's: a bound the expected type put on it is not proven for the call.
        let shared = shaped.len() > 1;
        Ok(shaped.into_iter().next().map(|(_, mut shape)| {
            if shared {
                shape.expected_only_formals.clear();
            }
            shape
        }))
    }

    /// kotlinc's overload ambiguity for `call`. No candidate shapes the call's lambdas, so each is
    /// then analysed as a standalone literal and reports its own diagnostics.
    pub(super) fn report_callable_ambiguity(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        name: &str,
        candidates: &[crate::libraries::FunctionInfo],
    ) {
        let args = match self.file.expr(call) {
            Expr::Call { args, .. } if self.call_has_error_argument(args) => return,
            Expr::Call { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let message = Self::ambiguous_candidates_message(name, candidates);
        self.diags
            .report_error(self.call_callee_name_span(call), message);
        self.report_unshaped_lambda_diagnostics(scope, &args, Some(name));
    }

    /// Report a call whose untyped lambda the applicable `candidates` would shape differently:
    /// kotlinc's overload ambiguity, and the lambda's own diagnostics as no candidate shapes it.
    pub(super) fn reject_ambiguous_lambda_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        name: &str,
        candidates: &[crate::libraries::FunctionInfo],
    ) -> Ty {
        self.report_callable_ambiguity(scope, call, name, candidates);
        self.set(call, Ty::Error)
    }

    /// Whether `left` and `right` give a lambda argument of `args` that declares no parameter
    /// types incomparable inputs: two concrete receivers, or two parameters at the same position of
    /// equally long lists, neither of which is a subtype of the other (`(Int) -> Unit` against
    /// `(String) -> Unit`, `Int.() -> Unit` against `String.() -> Unit`). Neither candidate is then
    /// more specific for that lambda.
    fn untyped_lambda_inputs_differ(
        &self,
        args: &[ExprId],
        left: &crate::symbol_resolver::LambdaCallShape,
        right: &crate::symbol_resolver::LambdaCallShape,
    ) -> bool {
        let parameters = |shape: &crate::symbol_resolver::LambdaCallShape, index: usize| {
            shape
                .param_types
                .as_ref()
                .and_then(|types| types.get(index))
                .cloned()
        };
        let receiver = |shape: &crate::symbol_resolver::LambdaCallShape, index: usize| {
            shape
                .receivers
                .as_ref()
                .and_then(|receivers| receivers.get(index))
                .copied()
                .flatten()
        };
        let subtype = |sub: Ty, sup: Ty| {
            crate::assignable::is_subtype(&crate::assignable::TyCtx::new(), self, sub, sup)
        };
        let incomparable = |left: Ty, right: Ty| {
            !left.mentions_ty_param()
                && !right.mentions_ty_param()
                && left != Ty::Error
                && right != Ty::Error
                && !subtype(left, right)
                && !subtype(right, left)
        };
        args.iter().enumerate().any(|(index, &argument)| {
            let Expr::Lambda { .. } = self.file.expr(argument) else {
                return false;
            };
            let declares_types = self
                .file
                .lambda_param_types
                .get(&argument.0)
                .is_some_and(|types| types.iter().any(Option::is_some));
            let (Some(left_parameters), Some(right_parameters)) =
                (parameters(left, index), parameters(right, index))
            else {
                return false;
            };
            let receivers_differ = matches!(
                (receiver(left, index), receiver(right, index)),
                (Some(left), Some(right)) if incomparable(left, right)
            );
            let parameters_differ = left_parameters.len() == right_parameters.len()
                && left_parameters
                    .iter()
                    .zip(&right_parameters)
                    .any(|(&left, &right)| incomparable(left, right));
            !declares_types && (receivers_differ || parameters_differ)
        })
    }

    /// The lambda call shape one receiver-less overload gives a call whose lambdas are untyped, or
    /// `None` when the overload cannot take the call's partially typed arguments.
    pub(super) fn top_level_overload_lambda_shape(
        &self,
        lexical_scope: &CheckerScope<'_>,
        o: &crate::libraries::FunctionInfo,
        call: UntypedLambdaCall<'_>,
        explicit_bounds: ExplicitTypeArgumentBounds,
    ) -> Option<crate::symbol_resolver::LambdaCallShape> {
        let UntypedLambdaCall {
            args,
            partial: arg_tys,
            arg_names,
            trailing_lambda,
            type_args,
            expected: expected_result,
        } = call;
        let semantic = o.semantic_signature();
        crate::trace_compiler!(
            "lambda_shape",
            "top-level shape candidate={} semantic={:?} call_sig={:?} arguments={}",
            o.callable.name,
            semantic.params,
            o.call_sig,
            arg_tys.len(),
        );
        let call_shape = self.contextual_call_shape(
            lexical_scope,
            &semantic.params,
            &o.call_sig,
            o.context_count,
            arg_names,
        )?;
        let argument_map = call_argument_parameter_indices(
            arg_tys.len(),
            call_shape.params.len(),
            arg_names,
            trailing_lambda,
            &call_shape.call_sig,
        )?
        .into_iter()
        .map(|parameter| call_shape.parameter_indices[parameter])
        .collect::<Vec<_>>();
        // EXPLICIT type arguments must match the overload's formal count exactly (kotlinc
        // rejects a partial list), so a mismatching overload cannot be the called one.
        if !semantic.admits_explicit_type_arguments(type_args.len()) {
            return None;
        }
        let whole_arrays = named_whole_array_varargs(&argument_map, arg_names, &o.call_sig);
        let partially_applicable = self.lambda_overload_partially_applicable(
            lexical_scope,
            o,
            None,
            (args, arg_tys),
            (&argument_map, &whole_arrays),
            ExplicitTypeArgumentProbe {
                arguments: type_args,
                bounds: explicit_bounds,
            },
        );
        crate::trace_compiler!(
            "lambda_shape",
            "top-level candidate={} params={:?} args={arg_tys:?} argument_map={argument_map:?} partially_applicable={partially_applicable}",
            o.callable.name,
            o.semantic_params(),
        );
        if !partially_applicable {
            return None;
        }
        self.lambda_shape_for_overload(
            o,
            None,
            (args, arg_tys),
            (&argument_map, &whole_arrays),
            type_args,
            CallResultConstraint::direct(expected_result),
        )
    }

    /// The lambda shape of an extension call, decided by the call's own pre-lambda candidate
    /// selection ([`Self::select_callable_candidate`] over the receiver's extension rung, every
    /// lambda argument still unanalyzed): its callable-tower rungs, declaration priorities,
    /// argument mapping and omitted defaults. The selected candidate shapes the lambdas. A tie is
    /// refined by the lambda's result where the specification allows it, and otherwise claims the
    /// call as ambiguous.
    pub(super) fn extension_lambda_shape(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        receiver: Ty,
        name: &str,
        untyped: UntypedLambdaCall<'_>,
    ) -> MemberExtensionLambdaShape {
        let family = crate::libraries::FunctionSet {
            overloads: self
                .stable_receiver_callables(receiver, name)
                .functions()
                .iter()
                .filter(|function| function.is_extension())
                .cloned()
                .collect(),
        };
        // Only the candidates that can take the already typed arguments, callable references
        // included, enter the selection, exactly as each would be checked before its lambdas.
        let src = self.fed_source();
        let shaped =
            crate::symbol_resolver::ranked_extension_overloads_by_recv(&src, receiver, &family)
                .into_iter()
                .filter_map(|(_, binding_receiver, overload)| {
                    self.extension_overload_shape(scope, name, overload, binding_receiver, untyped)
                        .map(|shape| {
                            let flexible =
                                self.extension_flexible_formals(call, overload, untyped, &shape);
                            (overload.clone(), flexible_lambda_inputs(shape, &flexible))
                        })
                })
                .collect::<Vec<_>>();
        // A lambda is admitted by its shape; any other argument still untyped is postponed
        // until the selected candidate supplies its expectation (`mapTo(HashSet()) { .. }`).
        let arg_tys = untyped
            .partial
            .iter()
            .zip(untyped.args)
            .map(|(ty, &argument)| match (ty, self.file.expr(argument)) {
                (Some(ty), _) => *ty,
                (None, Expr::Lambda { .. }) => Ty::Error,
                (None, _) => Ty::Pending,
            })
            .collect::<Vec<_>>();
        let selection = self.select_callable_candidate(
            scope,
            CallArgs {
                call,
                args: untyped.args,
                arg_tys: &arg_tys,
            },
            untyped.type_args,
            Some(receiver),
            CallResultConstraint::direct(untyped.expected),
            shaped
                .iter()
                .map(|(overload, _)| overload.clone())
                .collect::<Vec<_>>(),
        );
        let positions = match selection {
            // Kotlin resolves a call whose only shaped candidate is inapplicable to that
            // candidate, and still analyzes the lambda against it; its diagnostic is reported by
            // the call's own selection.
            None if shaped.len() == 1 => vec![0],
            None => return MemberExtensionLambdaShape::Absent,
            Some(
                CallableCandidateSelection::Selected(selected)
                | CallableCandidateSelection::MissingContext(selected),
            ) => selected.candidate_index.into_iter().collect::<Vec<_>>(),
            Some(CallableCandidateSelection::Ambiguous(_, positions)) => positions,
        };
        crate::trace_compiler!(
            "lambda_shape",
            "extension selection={name} receiver={receiver:?} candidates={} shaped={} chosen={positions:?}",
            family.overloads.len(),
            shaped.len(),
        );
        let tied = positions
            .iter()
            .map(|&position| (shaped[position].1.clone(), &shaped[position].0))
            .collect::<Vec<_>>();
        match self.lambda_tie_choice(untyped.args, tied) {
            LambdaTieChoice::Decided(shape) => shape,
            LambdaTieChoice::Refine { lambda, tied } => {
                self.refined_lambda_tie_shape(scope, name, (lambda, untyped.args[lambda]), tied)
            }
        }
    }

    /// The formals of the extension `overload` that the call's receiver and plain arguments all
    /// mark `EnhancedNullability`, so the lambdas' inputs of them are flexible.
    fn extension_flexible_formals(
        &self,
        call: ExprId,
        overload: &crate::libraries::FunctionInfo,
        untyped: UntypedLambdaCall<'_>,
        shape: &crate::symbol_resolver::LambdaCallShape,
    ) -> Vec<crate::types::TyParamName> {
        let Some(receiver) = self.call_receiver(call) else {
            return Vec::new();
        };
        let Some(generic) = overload.generic_sig.as_ref() else {
            return Vec::new();
        };
        let arguments = untyped
            .args
            .iter()
            .copied()
            .zip(shape.argument_parameters.iter().copied())
            .map(|(argument, declared)| (declared, argument))
            .collect::<Vec<_>>();
        self.marked_type_parameters(
            &generic.formals,
            generic.receiver.map(|declared| (declared, receiver)),
            &arguments,
        )
    }

    /// The shape of a call selected by its lambda's return type (`recv.sumOf { … }`): each lambda
    /// takes the receiver's element inputs, and nothing else is shaped.
    pub(super) fn lambda_return_overload_shape(
        &self,
        receiver: Ty,
        name: &str,
        args: &[ExprId],
    ) -> Option<crate::symbol_resolver::LambdaCallShape> {
        let params = self.lambda_return_overload_param_types(receiver, name)?;
        Some(crate::symbol_resolver::LambdaCallShape {
            generic_formals: Vec::new(),
            fixed_input_bindings: Default::default(),
            argument_parameters: Vec::new(),
            param_types: Some(
                args.iter()
                    .map(|&argument| match self.file.expr(argument) {
                        Expr::Lambda { .. } => params.clone(),
                        _ => Vec::new(),
                    })
                    .collect(),
            ),
            expected_types: None,
            fixed_expected_types: None,
            expected_only_formals: Vec::new(),
            bounded_results: None,
            receivers: None,
            context_counts: None,
            boxes_captures: None,
            inline: false,
        })
    }

    /// The lambda shape `overload` supplies when it is selected for `call` on `binding_receiver`.
    fn extension_overload_shape(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        overload: &crate::libraries::FunctionInfo,
        binding_receiver: Ty,
        call: UntypedLambdaCall<'_>,
    ) -> Option<crate::symbol_resolver::LambdaCallShape> {
        let UntypedLambdaCall {
            args,
            partial: arg_tys,
            arg_names,
            trailing_lambda,
            type_args,
            expected: expected_result,
        } = call;
        // Use the same semantic slot mapper as module/provider member expectations. This handles
        // reordered names, omitted defaults, and syntactic trailing lambdas together.
        let shape = self.contextual_call_shape(
            scope,
            &overload.semantic_params(),
            &overload.call_sig,
            overload.context_count,
            arg_names,
        )?;
        let argument_map = call_argument_parameter_indices(
            arg_tys.len(),
            shape.params.len(),
            arg_names,
            trailing_lambda,
            &shape.call_sig,
        )?
        .into_iter()
        .map(|parameter| shape.parameter_indices[parameter])
        .collect::<Vec<_>>();
        let whole_arrays = named_whole_array_varargs(&argument_map, arg_names, &overload.call_sig);
        if !self.lambda_overload_partially_applicable(
            scope,
            overload,
            Some(binding_receiver),
            (args, arg_tys),
            (&argument_map, &whole_arrays),
            ExplicitTypeArgumentProbe {
                arguments: type_args,
                bounds: ExplicitTypeArgumentBounds::Enforced,
            },
        ) {
            crate::trace_compiler!(
                "lambda_shape",
                "extension candidate={name} rejected before contextual typing"
            );
            return None;
        }
        let shape = self.lambda_shape_for_overload(
            overload,
            Some(binding_receiver),
            (args, arg_tys),
            (&argument_map, &whole_arrays),
            type_args,
            CallResultConstraint::direct(expected_result),
        )?;
        crate::trace_compiler!("lambda_shape", "extension candidate={name} shape={shape:?}");
        Some(shape)
    }

    /// The shape of a tie that the lambda's result refines. The lambda is probed against the first
    /// tied candidate's expectation, and the first candidate whose result accepts the probed
    /// results shapes the lambda. Without expectations, or when none accepts the results, the
    /// lambda is checked with an open result and call resolution refines the tie.
    fn refined_lambda_tie_shape(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        (position, lambda): (usize, ExprId),
        mut tied: Vec<crate::symbol_resolver::LambdaCallShape>,
    ) -> MemberExtensionLambdaShape {
        let expectations = tied
            .iter()
            .map(|shape| {
                let expected = shape.expected_types.as_ref()?.get(position).copied()??;
                match expected.non_null().kind() {
                    TyKind::Fun(signature) => Some(signature),
                    _ => None,
                }
            })
            .collect::<Option<Vec<_>>>();
        let inputs = tied[0]
            .param_types
            .as_ref()
            .and_then(|inputs| inputs.get(position))
            .cloned()
            .unwrap_or_default();
        let chosen = expectations.and_then(|expectations| {
            self.refine_tie_by_lambda_results(scope, (lambda, &inputs), &expectations, Some(name))
        });
        crate::trace_compiler!("lambda_shape", "extension refined tie chosen={chosen:?}");
        let Some(chosen) = chosen else {
            let mut shape = tied.swap_remove(0);
            if let Some(fixed) = shape
                .fixed_expected_types
                .as_mut()
                .and_then(|fixed| fixed.get_mut(position))
            {
                *fixed = None;
            }
            // No tied candidate accepted the probed result, so no tied candidate's result is the
            // lambda's expectation: it is checked open and the call's own selection refines the tie
            // (`maxOf { it.length }` leaves the `Double` and `Float` forms for the generic one).
            if let Some(expected) = shape
                .expected_types
                .as_mut()
                .and_then(|expected| expected.get_mut(position))
            {
                *expected = None;
            }
            return MemberExtensionLambdaShape::Selected(Box::new(shape));
        };
        MemberExtensionLambdaShape::Selected(Box::new(tied.swap_remove(chosen)))
    }

    /// What a tie of the extension call's ordinary selection decides for its lambdas. Tied
    /// candidates that shape the lambdas identically shape them together. The lambda's result
    /// refines the tie only where the specification allows it
    /// (`@OverloadResolutionByLambdaReturnType` on a tied candidate, exactly one lambda argument,
    /// and tied function types with the same inputs). Any other tie is an ambiguity that claims
    /// the call without shaping its lambdas.
    fn lambda_tie_choice(
        &self,
        args: &[ExprId],
        tied: Vec<(
            crate::symbol_resolver::LambdaCallShape,
            &crate::libraries::FunctionInfo,
        )>,
    ) -> LambdaTieChoice {
        let Some(((first, _), others)) = tied.split_first() else {
            return LambdaTieChoice::Decided(MemberExtensionLambdaShape::Absent);
        };
        if others.iter().all(|(shape, _)| shape == first) {
            return LambdaTieChoice::Decided(MemberExtensionLambdaShape::Selected(Box::new(
                first.clone(),
            )));
        }
        let refinable = tied.iter().any(|(_, overload)| {
            crate::symbol_resolver::postponed_lambda_selection::refines_by_lambda_result(overload)
        });
        let mut lambdas = args
            .iter()
            .enumerate()
            .filter(|(_, &argument)| matches!(self.file.expr(argument), Expr::Lambda { .. }))
            .map(|(position, _)| position);
        let (Some(lambda), None) = (lambdas.next(), lambdas.next()) else {
            return LambdaTieChoice::Decided(MemberExtensionLambdaShape::Ambiguous);
        };
        let inputs = tied
            .iter()
            .map(|(shape, _)| {
                crate::symbol_resolver::postponed_lambda_selection::lambda_inputs(
                    shape.expected_types.as_ref()?.get(lambda).copied()??,
                )
            })
            .collect::<Vec<_>>();
        let same_inputs =
            crate::symbol_resolver::postponed_lambda_selection::same_lambda_inputs(&inputs);
        crate::trace_compiler!(
            "lambda_shape",
            "extension tie refinable={refinable} same_inputs={same_inputs}"
        );
        if !refinable || !same_inputs {
            return LambdaTieChoice::Decided(MemberExtensionLambdaShape::Ambiguous);
        }
        LambdaTieChoice::Refine {
            lambda,
            tied: tied.into_iter().map(|(shape, _)| shape).collect(),
        }
    }
}

/// What an extension call's pre-lambda selection decides for its lambdas.
enum LambdaTieChoice {
    Decided(MemberExtensionLambdaShape),
    /// A tie that the result of the lambda argument at `lambda` refines.
    Refine {
        lambda: usize,
        tied: Vec<crate::symbol_resolver::LambdaCallShape>,
    },
}

/// Whether the pre-lambda applicability probe rejects a candidate whose explicit type arguments
/// break their declared bounds. Chosen once for a call: enforced while overloads compete, deferred
/// when the only overload is already the selected call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ExplicitTypeArgumentBounds {
    Enforced,
    /// The call's diagnostics report the bound; the candidate still shapes the call's lambdas.
    Deferred,
}

/// The call's explicit type arguments and whether this probe treats a bound violation as
/// inapplicable. They travel together into the pre-lambda applicability check.
#[derive(Clone, Copy)]
pub(super) struct ExplicitTypeArgumentProbe<'a> {
    pub(super) arguments: &'a [Ty],
    pub(super) bounds: ExplicitTypeArgumentBounds,
}

/// Every type argument is written and resolved, so no argument constraint can change them.
fn fully_explicit_type_arguments(type_args: &[Ty]) -> bool {
    !type_args.is_empty()
        && type_args
            .iter()
            .all(|argument| !argument.mentions_error() && !argument.mentions_pending())
}

/// The selected lambda shape's per-slot facts, as a bare call's postponed lambda analysis reads
/// them. Without a selected shape every fact is absent and the shape is not inline.
pub(super) struct SelectedLambdaInputs {
    pub(super) param_types: Option<Vec<Vec<Ty>>>,
    pub(super) expected_types: Option<Vec<Option<Ty>>>,
    pub(super) fixed_expected_types: Option<Vec<Option<Ty>>>,
    pub(super) generic_formals: Vec<crate::types::TyParamName>,
    /// Per-param receiver function type for a classpath top-level HOF (`NavHost(builder:
    /// NGB.()->Unit){…}`): a lambda to such a param binds its implicit `this` to the receiver.
    /// From `@Metadata`'s `@ExtensionFunctionType`, so it needs no JVM `Signature` and also drives a
    /// krusty-emitted module's HOF whose `Signature` attribute is absent. `None` for a user fn.
    pub(super) receivers: Option<Vec<Option<Ty>>>,
    pub(super) context_counts: Option<Vec<usize>>,
    /// Per-param `crossinline`/`noinline`: a mutable local such a lambda captures is `Ref`-boxed
    /// (see `InlineParameterModifier::boxes_captures`), not an inline splice's.
    pub(super) boxes_captures: Option<Vec<Option<bool>>>,
    /// The shape's own callable may be a companion's `operator fun invoke` rather than a top-level
    /// function; its inline flag decides where a lambda's `return` may go.
    pub(super) inline: bool,
}

impl SelectedLambdaInputs {
    pub(super) fn of(shape: Option<&crate::symbol_resolver::LambdaCallShape>) -> Self {
        Self {
            param_types: shape.and_then(|shape| shape.param_types.clone()),
            expected_types: shape.and_then(|shape| shape.expected_types.clone()),
            fixed_expected_types: shape.and_then(|shape| shape.fixed_expected_types.clone()),
            generic_formals: shape
                .map(|shape| shape.generic_formals.clone())
                .unwrap_or_default(),
            receivers: shape.and_then(|shape| shape.receivers.clone()),
            context_counts: shape.and_then(|shape| shape.context_counts.clone()),
            boxes_captures: shape.and_then(|shape| shape.boxes_captures.clone()),
            inline: shape.is_some_and(|shape| shape.inline),
        }
    }
}

/// An empty slot without a function expectation carries no callable shape. In particular,
/// shaping a neighboring function argument must leave nominal SAM arguments deferred, while an
/// uncontextualized type-parameter slot (`x: T` beside `f: (T) -> T`) still runs through
/// postponed lambda checking so its checked function type binds `T`.
pub(super) fn postponed_lambda_inputs<'a>(
    parameters: Option<&'a [Vec<Ty>]>,
    expected: Option<&[Option<Ty>]>,
    declared: Option<Ty>,
    argument: usize,
) -> Option<&'a [Ty]> {
    let inputs = parameters?.get(argument)?;
    let has_function_expectation = expected
        .and_then(|types| types.get(argument))
        .is_some_and(Option::is_some);
    let is_uncontextualized_formal = matches!(
        declared.map(|ty| ty.non_null().kind()),
        Some(TyKind::TyParam(_, _) | TyKind::Var(_, _))
    );
    (!inputs.is_empty() || has_function_expectation || is_uncontextualized_formal).then_some(inputs)
}

/// Seed a call's known bindings with the formals the selected shape's explicit type arguments and
/// receiver fixed before any argument was analyzed. An implicit receiver's extension (`runningFold`
/// inside an extension of `List<E>`) proves `T = E` only through its shape, so its lambdas'
/// rechecks would otherwise keep the declaration's own `T`. A binding the call already knows wins.
pub(super) fn seed_fixed_input_bindings(
    shape: Option<&crate::symbol_resolver::LambdaCallShape>,
    known: &mut crate::symbol_resolver::GSigBinds,
) {
    for (formal, actual) in shape.iter().flat_map(|shape| &shape.fixed_input_bindings) {
        known.entry(*formal).or_insert(*actual);
    }
}

/// `parameter` when it is not a type variable the call's bindings already fix; such a variable has
/// a type, so a lambda passed for it takes its shape from that type, not from analysis alone.
pub(super) fn unfixed_parameter(
    parameter: Ty,
    bindings: &crate::symbol_resolver::GSigBinds,
) -> Option<Ty> {
    let fixed = parameter
        .non_null()
        .ty_param_name()
        .is_some_and(|formal| bindings.get(formal).is_some());
    (!fixed).then_some(parameter)
}

/// The shape a provider member family gives a call's functional arguments.
pub(super) struct ProviderLambdaShape {
    pub(super) references: Option<super::lambda_expectation::MemberReferenceShape>,
    pub(super) expectations: Vec<Option<FunctionalArgumentExpectation>>,
    /// Per source argument, the selected candidate's parameter for a lambda literal, with the
    /// bindings already known applied. A lambda whose parameter is a bare type variable has no
    /// expectation above: it is analysed as a standalone literal.
    pub(super) selected_parameters: Vec<Option<Ty>>,
    /// Whether a candidate accepts the arguments. Otherwise this is the shape of the one candidate
    /// an inapplicable call is reported against, which counts only once every other source of the
    /// call has declined.
    pub(super) accepted: bool,
}

/// Every source of a lambda argument's shape for one member call, decided in ONE place.
///
/// These used to be consulted as separate channels at each call site, in a priority order written
/// out again at every site: a member's expectation, a member extension's parameter types, an
/// extension's shape, a module member's shape, and a provider member's expectations, first to
/// answer winning. Writing the order repeatedly is how the orders came to disagree — the member
/// channel answering first meant `{ entry -> … }` against `Map.forEach` was shaped by the
/// two-parameter Java `BiConsumer` and the Kotlin extension never got its turn.
///
/// Precedence is a WHOLE-CALL decision: once a source member or an extension supplies a shape, an
/// empty slot is never filled from a different provider's candidate, because two candidates that
/// cannot both be selected must not contribute expectations to one call.
pub(super) struct CallLambdaShaping {
    pub(super) references: Option<super::lambda_expectation::MemberReferenceShape>,
    /// The selected module member's shape, when a member was selected at all.
    pub(super) module: Option<MemberLambdaShape>,
    /// A member extension's, else an extension's.
    pub(super) extension: Option<crate::symbol_resolver::LambdaCallShape>,
    /// A semantic provider's, consulted only when nothing above answered.
    pub(super) provider: Option<Vec<Option<FunctionalArgumentExpectation>>>,
    /// The parameters the provider's applicable candidate selects for the call's lambda literals,
    /// when no member or extension shaped the call. A lambda whose parameter is a bare type
    /// variable has no expectation above and is analysed as a standalone literal.
    pub(super) provider_parameters: Option<Vec<Option<Ty>>>,
}

/// Whether receiver member shaping includes standalone inner-classifier constructors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValueMemberFamilyScope {
    MemberLevel,
    ExplicitReceiver,
}

impl Checker<'_> {
    /// The member family `receiver.name(...)` selects from: the receiver's member overloads, joined
    /// by the inner-classifier constructors `family_scope` exposes beside them.
    pub(super) fn value_member_family(
        &self,
        receiver: Ty,
        name: &str,
        family_scope: ValueMemberFamilyScope,
    ) -> ProviderMemberFamily {
        let mut members = self.resolver().member_overloads(receiver, name);
        if family_scope == ValueMemberFamilyScope::ExplicitReceiver || !members.is_empty() {
            members.splice(
                0..0,
                self.member_level_constructor_candidates(receiver, name),
            );
        }
        ProviderMemberFamily {
            result_constraint: CallResultConstraint::None,
            receiver: Some(receiver),
            members,
        }
    }

    /// Decide, ONCE, where each lambda argument of a member call gets its shape — including the
    /// safe-call arguments typed from the selected receiver callable.
    ///
    /// Every source is asked here in one order, rather than each call site repeating the order for
    /// itself. See [`CallLambdaShaping`] for why the repetition mattered.
    ///
    /// `module_member` is the source member the call already selected, with its generic plan.
    pub(super) fn call_lambda_shaping(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        (receiver, name, family_scope): (Ty, &str, ValueMemberFamilyScope),
        untyped: UntypedLambdaCall<'_>,
        result_constraint: CallResultConstraint,
        module_member: Option<(&crate::libraries::LibraryMember, Option<&GenericMemberPlan>)>,
    ) -> CallLambdaShaping {
        let UntypedLambdaCall {
            args,
            partial,
            arg_names,
            trailing_lambda,
            type_args: explicit_type_args,
            expected: _,
        } = untyped;
        let method_sig = module_member.map(|(member, _)| member);
        let generic_member = module_member.and_then(|(_, plan)| plan);
        let mut module = method_sig.and_then(|member| {
            let contextual = self.contextual_call_shape(
                scope,
                &member.params,
                &member.call_sig,
                member.context_count,
                arg_names,
            )?;
            module_member_lambda_shape(
                &self.fed_source(),
                member,
                generic_member,
                &contextual,
                self.written_call_arguments(args, arg_names, trailing_lambda),
            )
        });
        // A member normally supplies the call's lambda shape. A member that needs lambda-to-SAM
        // conversion does not suppress a conversion-free extension, because the overload selector
        // applies that same preference before member precedence.
        let mut provider_candidate = method_sig
            .is_none()
            .then(|| {
                self.provider_member_lambda_expectations(
                    scope,
                    call,
                    ProviderMemberFamily {
                        result_constraint,
                        ..self.value_member_family(receiver, name, family_scope)
                    },
                    name,
                    (args, partial),
                    explicit_type_args,
                )
            })
            .flatten();
        let provider_parameters = provider_candidate
            .as_ref()
            .filter(|shape| shape.accepted)
            .map(|shape| shape.selected_parameters.clone());
        let provider_references = provider_candidate
            .as_mut()
            .and_then(|shape| shape.references.take());
        let provider_shape =
            provider_candidate.filter(|shape| shape.expectations.iter().any(Option::is_some));
        let (provider, reported_against) = match provider_shape {
            Some(shape) if shape.accepted => (Some(shape.expectations), None),
            Some(shape) => (None, Some(shape.expectations)),
            None => (None, None),
        };
        let provider_needs_sam = provider
            .as_ref()
            .is_some_and(|expectations| expectations.iter().flatten().any(|it| it.sam_conversion));
        // An extension is worth looking up only for a call that HAS a lambda or callable-reference
        // argument to shape, on a receiver that typed at all — the member-call path has always
        // guarded its extension lookups this way, and the lookup is the expensive part.
        let shapeable = receiver != Ty::Error
            && args.iter().any(|&argument| {
                matches!(self.file.expr(argument), Expr::CallableRef { .. })
                    || self.file.yields_lambda_literal(argument)
            });
        let consider_extension =
            shapeable && method_sig.is_none() && (provider.is_none() || provider_needs_sam);
        let member_extension = if consider_extension {
            self.member_extension_lambda_shape(
                scope,
                result_constraint,
                MemberExtensionCall {
                    extension_receiver: receiver,
                    name,
                    args,
                    partial_arg_tys: partial,
                    arg_names,
                    explicit_type_args,
                    trailing_lambda,
                },
            )
        } else {
            member_extension_selection::MemberExtensionLambdaShape::Absent
        };
        let member_extension_claimed = !matches!(
            &member_extension,
            member_extension_selection::MemberExtensionLambdaShape::Absent
        );
        // An ambiguous extension rung claims the call just as an ambiguous member-extension rung
        // does: no later source may shape its lambdas.
        let mut extension_claimed = member_extension_claimed;
        let extension = member_extension.selected().or_else(|| {
            if !consider_extension || extension_claimed {
                return None;
            }
            let shape = self.extension_lambda_shape(scope, call, receiver, name, untyped);
            extension_claimed = matches!(
                shape,
                member_extension_selection::MemberExtensionLambdaShape::Ambiguous
            );
            shape.selected()
        });
        // A call selected by the lambda's RETURN type (`recv.sumOf { … }`) has no JVM method under
        // its source name, so every signature-driven source above misses it. It is the last source
        // asked, and it is asked HERE rather than at the call site so that the decision stays one
        // decision: the selector's `it` comes from the receiver's element type, at the lambda's own
        // argument position.
        let extension = extension.or_else(|| {
            if !consider_extension || extension_claimed {
                return None;
            }
            self.lambda_return_overload_shape(receiver, name, args)
        });
        // The same fitness rule, applied to the other carrier. See
        // [`Self::shape_fits_written_lambdas`] for why the two count parameters differently.
        let extension = extension.filter(|shape| self.shape_fits_written_lambdas(args, shape));
        let provider = (!member_extension_claimed && (extension.is_none() || !provider_needs_sam))
            .then_some(provider)
            .flatten();
        // No source accepts the call: kotlinc analyzes its functional arguments against the one
        // member the call is then reported against. An inapplicable member must not block an
        // extension that does accept them, so that shape counts only after every source declined.
        let provider = provider.or_else(|| {
            (extension.is_none() && !extension_claimed)
                .then_some(reported_against)
                .flatten()
        });
        let provider_parameters = (module.is_none() && extension.is_none() && !extension_claimed)
            .then_some(provider_parameters)
            .flatten();
        let references = module
            .as_mut()
            .and_then(|module| module.references.take())
            .or_else(|| {
                if provider.is_some() && extension.is_none() {
                    provider_references
                } else {
                    None
                }
            });
        CallLambdaShaping {
            references,
            module,
            extension,
            provider,
            provider_parameters,
        }
    }
}

/// The shape's lambda inputs of the call's flexible formals as the flexible `T!` they are.
fn flexible_lambda_inputs(
    mut shape: crate::symbol_resolver::LambdaCallShape,
    flexible: &[crate::types::TyParamName],
) -> crate::symbol_resolver::LambdaCallShape {
    use super::enhanced_values::{flexible_function_inputs, flexible_input};
    if flexible.is_empty() {
        return shape;
    }
    for (index, declared) in shape.argument_parameters.clone().into_iter().enumerate() {
        let TyKind::Fun(function) = declared.non_null().kind() else {
            continue;
        };
        if let Some(inputs) = shape
            .param_types
            .as_mut()
            .and_then(|inputs| inputs.get_mut(index))
        {
            for (input, &declared) in inputs.iter_mut().zip(&function.params) {
                *input = flexible_input(declared, *input, flexible);
            }
        }
        if let Some(expected) = shape
            .expected_types
            .as_mut()
            .and_then(|expected| expected.get_mut(index))
            .and_then(Option::as_mut)
        {
            *expected = flexible_function_inputs(declared, *expected, flexible);
        }
    }
    shape
}

/// The callable type a conditional argument at `index` is expected to have: what the selected
/// module member declares, else what an extension does, else what a provider member does.
pub(super) fn conditional_argument_type(
    module: Option<&MemberLambdaShape>,
    extension: Option<&[Option<Ty>]>,
    provider: Option<&[Option<FunctionalArgumentExpectation>]>,
    index: usize,
) -> Option<Ty> {
    module
        .and_then(|shape| shape.expected_types.get(index))
        .or_else(|| extension?.get(index))
        .or_else(|| Some(&provider?.get(index)?.as_ref()?.callable_type))
        .copied()
        .flatten()
}
