//! Structural evaluation of compact signature expressions through the ordinary resolver adapter.

use super::*;
use crate::integer_constant::IntegerConstant;
use crate::types::TyKind;

mod declaration_publication;
mod implicit_it;
mod postponed_arguments;
mod result_abbreviations;
mod result_settling;
use implicit_it::ImplicitItDecision;
use result_abbreviations::{call_abbreviations, result_abbreviation};

/// How many nested expression nodes the evaluation descends between checks of the remaining
/// stack. Checking before the first node and then every 64 nested nodes keeps the largest
/// unchecked run well below one grown segment, without paying `stacker`'s probe for every node.
const EXPRESSION_STACK_CHECK_INTERVAL: usize = 64;

/// The sole structural evaluator for [`SigExpr`]. It knows only how graph nodes compose; every
/// semantic decision is delegated to [`SignatureSemantics`].
pub struct ResolverBackedSignatureEvaluator<'a, S> {
    semantics: &'a S,
}

impl<'a, S> ResolverBackedSignatureEvaluator<'a, S> {
    pub const fn new(semantics: &'a S) -> Self {
        Self { semantics }
    }
}

impl<S: SignatureSemantics> SignatureConstraintEvaluator
    for ResolverBackedSignatureEvaluator<'_, S>
{
    fn evaluate(
        &self,
        declaration: DeclarationId,
        result: SigExprId,
        graph: &SignatureGraph,
        demand: &mut SignatureDemand<'_>,
    ) -> Result<ResolvedSignature, DiagnosticId> {
        /// Recover integer-constant provenance from nodes whose types have already been resolved.
        /// Binary folding is delegated to semantic policy after `select_binary` populated `memo`;
        /// parser structure alone never declares an operator foldable.
        fn evaluated_integer_literal<S: SignatureSemantics>(
            semantics: &S,
            expression: SigExprId,
            graph: &SignatureGraph,
            memo: &HashMap<SigExprId, ResolvedTy>,
        ) -> Option<IntegerConstant> {
            match graph.expr(expression)? {
                SigExpr::IntegerLiteral(value) => Some(IntegerConstant::Signed(value)),
                SigExpr::UnsignedIntegerLiteral(value) => Some(IntegerConstant::Unsigned(value)),
                SigExpr::Join { operands, .. } => {
                    let operands = graph.operands(operands);
                    if operands.is_empty() {
                        return None;
                    }
                    let mut constants = Vec::with_capacity(operands.len());
                    for &operand in operands {
                        let constant = evaluated_integer_literal(semantics, operand, graph, memo)?;
                        let ty = memo.get(&operand)?.get().non_null();
                        match (ty, constant.is_unsigned()) {
                            (Ty::Int, false) | (Ty::UInt, true) => constants.push(constant),
                            _ => return None,
                        }
                    }
                    IntegerConstant::representative(&constants)
                }
                SigExpr::Binary {
                    operator, lhs, rhs, ..
                } => {
                    let lhs_value = evaluated_integer_literal(semantics, lhs, graph, memo)?;
                    let rhs_value = evaluated_integer_literal(semantics, rhs, graph, memo)?;
                    semantics.fold_selected_integer_binary(
                        operator,
                        *memo.get(&lhs)?,
                        lhs_value,
                        *memo.get(&rhs)?,
                        rhs_value,
                        *memo.get(&expression)?,
                    )
                }
                SigExpr::Sequence { result, .. }
                | SigExpr::ScopedReceiver { result, .. }
                | SigExpr::MutableLocalFlow {
                    current: result, ..
                }
                | SigExpr::NonNullable(result)
                | SigExpr::NotNullOperator(result)
                | SigExpr::Substitute { base: result, .. } => {
                    evaluated_integer_literal(semantics, result, graph, memo)
                }
                _ => None,
            }
        }

        /// Give each integer-constant operand the non-null primitive fixed by the other operands.
        ///
        /// All-constant joins stay constants: `if (c) 1 else 2` is still `Int`. A constant that
        /// does not fit the sibling primitive leaves every operand unchanged.
        fn adapt_integer_constant_operands<S: SignatureSemantics>(
            semantics: &S,
            operands: &[SigExprId],
            resolved: &mut [ResolvedTy],
            graph: &SignatureGraph,
            memo: &HashMap<SigExprId, ResolvedTy>,
            scope: SignatureScope,
            origin: OriginId,
        ) {
            let constants = operands
                .iter()
                .zip(resolved.iter())
                .map(|(operand, ty)| {
                    let value = evaluated_integer_literal(semantics, *operand, graph, memo)?;
                    matches!(ty.get().non_null(), Ty::Int | Ty::UInt).then_some(value)
                })
                .collect::<Vec<_>>();
            if constants.iter().all(Option::is_some) || constants.iter().all(Option::is_none) {
                return;
            }
            let concrete = resolved
                .iter()
                .zip(&constants)
                .filter(|(_, constant)| constant.is_none())
                .map(|(ty, _)| *ty)
                .collect::<Vec<_>>();
            let Ok(sibling) = (if concrete.len() == 1 {
                Ok(concrete[0])
            } else {
                semantics.least_upper_bound(scope, origin, &concrete)
            }) else {
                return;
            };
            let mut adapted = Vec::with_capacity(resolved.len());
            for (ty, constant) in resolved.iter().zip(&constants) {
                if let Some(value) = *constant {
                    let Some(next) = semantics.adapted_integer_constant_branch(*ty, value, sibling)
                    else {
                        return;
                    };
                    adapted.push(next);
                } else {
                    adapted.push(*ty);
                }
            }
            resolved.copy_from_slice(&adapted);
        }

        fn argument_probe<'a, S: SignatureSemantics>(
            semantics: &S,
            owner: DeclarationId,
            argument: &'a SigCallArgument,
            graph: &'a SignatureGraph,
            demand: &mut SignatureDemand<'_>,
            memo: &mut HashMap<SigExprId, ResolvedTy>,
            computing: &mut crate::fx_hash::HashSet<SigExprId>,
        ) -> Result<SigCallArgumentProbe<'a>, DiagnosticId> {
            let name = argument.name.map(|name| {
                graph
                    .name(name)
                    .expect("a call-argument name must belong to its graph")
            });
            if let Some(SigExpr::ContextualFunction {
                parameters,
                implicit_it,
                ..
            }) = graph
                .yielded_contextual_function(argument.value)
                .and_then(|function| graph.expr(function))
            {
                let parameter_types = if implicit_it {
                    Box::default()
                } else {
                    graph
                        .operands(parameters)
                        .iter()
                        .map(|parameter| match graph.expr(*parameter) {
                            Some(SigExpr::ContextualParameter(_) | SigExpr::ImplicitIt { .. }) => {
                                Ok(None)
                            }
                            _ => evaluate_expression(
                                semantics, owner, *parameter, graph, demand, memo, computing,
                            )
                            .map(Some),
                        })
                        .collect::<Result<Vec<_>, _>>()?
                        .into_boxed_slice()
                };
                return Ok(SigCallArgumentProbe::PostponedLambda {
                    parameter_types,
                    implicit_it,
                    name,
                    spread: argument.spread,
                    trailing_lambda: argument.trailing_lambda,
                });
            }
            if matches!(
                graph.expr(argument.value),
                Some(SigExpr::CallableReference(_) | SigExpr::BoundCallableReference { .. })
            ) {
                return Ok(SigCallArgumentProbe::PostponedCallableReference {
                    name,
                    spread: argument.spread,
                });
            }
            let defer_to_expectation = |argument: &'a SigCallArgument| {
                // The type is only an overload-probing placeholder. `contextual_call` makes the
                // semantic adapter ignore it as evidence and return the selected parameter; final
                // materialization then re-evaluates the call under that expectation.
                let placeholder = ResolvedTy::new(Ty::ty_param(
                    "\0sig:wrapped-contextual-call-result",
                    Ty::nullable(Ty::obj("kotlin/Any")),
                ))
                .expect("a signature-only type variable is publishable inside graph evaluation");
                SigCallArgumentProbe::Typed(ResolvedSigCallArgument {
                    ty: placeholder,
                    origin: argument.origin,
                    name,
                    spread: argument.spread,
                    integer_literal: None,
                    lambda: argument.lambda,
                    trailing_lambda: argument.trailing_lambda,
                    contextual_call: true,
                    wrapped_contextual_call: true,
                })
            };
            if wrapped_contextual_call(argument.value, graph) {
                return Ok(defer_to_expectation(argument));
            }
            let ty = if call_with_postponed_lambda(argument.value, graph) {
                match postponed_arguments::transactional(
                    semantics,
                    memo,
                    computing,
                    |memo, computing| {
                        evaluate_expression(
                            semantics,
                            owner,
                            argument.value,
                            graph,
                            demand,
                            memo,
                            computing,
                        )
                    },
                ) {
                    Ok((ty, _)) => ty,
                    // A call whose own postponed lambda needs a variable only the enclosing
                    // parameter fixes (`sortedWith(compareBy { it.id })`) cannot be typed before that
                    // parameter is selected; it is re-evaluated under it.
                    Err(_) => return Ok(defer_to_expectation(argument)),
                }
            } else {
                evaluate_expression(
                    semantics,
                    owner,
                    argument.value,
                    graph,
                    demand,
                    memo,
                    computing,
                )?
            };
            Ok(SigCallArgumentProbe::Typed(ResolvedSigCallArgument {
                ty,
                origin: argument.origin,
                name,
                spread: argument.spread,
                integer_literal: evaluated_integer_literal(semantics, argument.value, graph, memo),
                lambda: argument.lambda,
                trailing_lambda: argument.trailing_lambda,
                contextual_call: call_result(argument.value, graph),
                wrapped_contextual_call: false,
            }))
        }

        /// A nested call argument whose type still carries formals its own inputs did not fix is a
        /// provisional result; the enclosing call owns those variables.
        fn with_nested_result_variables<'a, S: SignatureSemantics>(
            semantics: &S,
            scope: SignatureScope,
            nested_call: bool,
            argument: ResolvedSigCallArgument<'a>,
        ) -> Result<ResolvedSigCallArgument<'a>, DiagnosticId> {
            if !nested_call || argument.lambda || !argument.ty.get().mentions_ty_param() {
                return Ok(argument);
            }
            Ok(ResolvedSigCallArgument {
                ty: semantics.nested_result_variables(scope, argument.ty)?,
                ..argument
            })
        }

        /// The lambda literal `expression` typed beside a value of the function type `sibling`:
        /// it takes that shape's inputs and `suspend`, and keeps its own result. `None` when
        /// either is not such a thing or the body does not type.
        fn lambda_beside_function<S: SignatureSemantics>(
            semantics: &S,
            expression: SigExprId,
            sibling: ResolvedTy,
            origin: OriginId,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Option<ResolvedTy> {
            if !matches!(
                evaluation.graph.expr(expression),
                Some(SigExpr::ContextualFunction { .. })
            ) {
                return None;
            }
            let TyKind::Fun(shape) = sibling.get().non_null().kind() else {
                return None;
            };
            let result = Ty::ty_param("#result", Ty::nullable(Ty::obj("kotlin/Any")));
            let shape =
                ResolvedTy::new(shape.with_components(shape.params.clone(), result)).ok()?;
            let literal = SigCallArgument {
                value: expression,
                origin,
                name: None,
                spread: false,
                lambda: true,
                trailing_lambda: false,
            };
            materialize_argument(
                semantics,
                &literal,
                &SigCallArgumentExpectation::new(Some(shape), false),
                // The literal outlives only this call, so the evaluation is reborrowed for it.
                &mut ExpressionEvaluation {
                    owner: evaluation.owner,
                    graph: evaluation.graph,
                    demand: &mut *evaluation.demand,
                    memo: &mut *evaluation.memo,
                    computing: &mut *evaluation.computing,
                },
            )
            .ok()
            .map(|typed| typed.ty)
        }

        fn materialize_argument<'a, S: SignatureSemantics>(
            semantics: &S,
            argument: &SigCallArgument,
            expectation: &SigCallArgumentExpectation,
            evaluation: &mut ExpressionEvaluation<'a, '_>,
        ) -> Result<ResolvedSigCallArgument<'a>, DiagnosticId> {
            let owner = evaluation.owner;
            let graph = evaluation.graph;
            let demand = &mut *evaluation.demand;
            let memo = &mut *evaluation.memo;
            let computing = &mut *evaluation.computing;
            let name = argument.name.map(|name| {
                graph
                    .name(name)
                    .expect("a call-argument name must belong to its graph")
            });
            if matches!(
                graph.expr(argument.value),
                Some(SigExpr::CallableReference(_) | SigExpr::BoundCallableReference { .. })
            ) {
                let mut sub_evaluation = ExpressionEvaluation {
                    owner,
                    graph,
                    demand,
                    memo,
                    computing,
                };
                let ty = evaluate_callable_reference(
                    semantics,
                    argument.value,
                    expectation,
                    &mut sub_evaluation,
                )?;
                return Ok(ResolvedSigCallArgument {
                    ty,
                    origin: argument.origin,
                    name,
                    spread: argument.spread,
                    integer_literal: None,
                    lambda: argument.lambda,
                    trailing_lambda: argument.trailing_lambda,
                    contextual_call: false,
                    wrapped_contextual_call: false,
                });
            }
            // A conditional that yields function literals shapes each of them by the same
            // parameter and joins what its branches produce.
            if graph
                .yielded_contextual_function(argument.value)
                .is_some_and(|function| function != argument.value)
            {
                let mut sub_evaluation = ExpressionEvaluation {
                    owner,
                    graph,
                    demand,
                    memo,
                    computing,
                };
                let ty = materialize_yielded_functions(
                    semantics,
                    argument,
                    argument.value,
                    expectation,
                    &mut sub_evaluation,
                )?;
                return Ok(ResolvedSigCallArgument {
                    ty,
                    origin: argument.origin,
                    name,
                    spread: argument.spread,
                    integer_literal: None,
                    lambda: argument.lambda,
                    trailing_lambda: argument.trailing_lambda,
                    contextual_call: false,
                    wrapped_contextual_call: false,
                });
            }
            if matches!(
                graph.expr(argument.value),
                Some(SigExpr::ContextualFunction { .. })
            ) {
                let ty = materialize_function_literal(
                    semantics,
                    argument.value,
                    expectation,
                    &mut ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )?;
                return Ok(ResolvedSigCallArgument {
                    ty,
                    origin: argument.origin,
                    name,
                    spread: argument.spread,
                    integer_literal: None,
                    lambda: argument.lambda,
                    trailing_lambda: argument.trailing_lambda,
                    contextual_call: false,
                    wrapped_contextual_call: false,
                });
            }
            let mut sub_evaluation = ExpressionEvaluation {
                owner,
                graph,
                demand,
                memo,
                computing,
            };
            let ty = match expectation.ty.and_then(|expected| {
                evaluate_expression_with_expected(
                    semantics,
                    argument.value,
                    expected,
                    &mut sub_evaluation,
                )
            }) {
                Some(result) => result?,
                None => evaluate_expression(
                    semantics,
                    owner,
                    argument.value,
                    graph,
                    demand,
                    memo,
                    computing,
                )?,
            };
            Ok(ResolvedSigCallArgument {
                ty,
                origin: argument.origin,
                name,
                spread: argument.spread,
                integer_literal: evaluated_integer_literal(semantics, argument.value, graph, memo),
                lambda: argument.lambda,
                trailing_lambda: argument.trailing_lambda,
                contextual_call: false,
                wrapped_contextual_call: false,
            })
        }

        /// Whether a literal with `parameters` written value parameters, or only a possible
        /// implicit `it`, can have the function type `shape`.
        fn literal_takes_shape(
            shape: &crate::types::FnSig,
            parameters: usize,
            implicit_it: bool,
        ) -> bool {
            let inputs =
                shape.context_count.min(shape.params.len()) + usize::from(shape.has_receiver);
            let values = shape.params.len().saturating_sub(inputs);
            if implicit_it {
                values <= 1
            } else {
                values == parameters
            }
        }

        /// Type a function literal under `expectation`. A literal without a functional
        /// expectation has its natural type when everything it reads is written in it.
        fn materialize_function_literal<S: SignatureSemantics>(
            semantics: &S,
            literal: SigExprId,
            expectation: &SigCallArgumentExpectation,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            let owner = evaluation.owner;
            let graph = evaluation.graph;
            let demand = &mut *evaluation.demand;
            let memo = &mut *evaluation.memo;
            let computing = &mut *evaluation.computing;
            let Some(SigExpr::ContextualFunction {
                parameters,
                result,
                labeled_receiver,
                scope,
                origin,
                implicit_it,
                suspend,
            }) = graph.expr(literal)
            else {
                unreachable!("only a contextual function literal is typed under an expectation")
            };
            let contextual_declaration = graph
                .scope(scope)
                .expect("a contextual function must retain its declaration scope")
                .owner;
            let Some(expected) = expectation.ty else {
                // A lambda passed to a non-functional parameter (for example `Any`) has no
                // contextual function shape. Kotlin still gives an arrow-less, parameter-less
                // literal its natural `() -> R` type. The placeholder for a possible implicit
                // `it` is deliberately omitted here; it only becomes a parameter when a
                // functional expectation supplies that parameter.
                if implicit_it {
                    let read = graph.operands(parameters)[0];
                    let decision = ImplicitItDecision::without_own(read, result, graph);
                    record_implicit_it(read, decision, graph, memo);
                    semantics.enter_deferred_body(contextual_declaration);
                    let result = evaluate_expression(
                        semantics, owner, result, graph, demand, memo, computing,
                    );
                    semantics.exit_deferred_body(contextual_declaration);
                    let result = result?;
                    return semantics.make_contextual_function_type(
                        ContextualFunctionSite {
                            declaration: contextual_declaration,
                            argument: origin,
                        },
                        &[],
                        result,
                        0,
                        false,
                        suspend,
                    );
                }
                // A lambda whose value parameters all carry written types also has a natural
                // function type without an expectation. It was retained as contextual because a
                // selected callable may still contribute context/receiver inputs; if selection
                // supplies none, evaluate exactly the written inputs and ordinary body result.
                let mut resolved_parameters = Vec::new();
                for parameter in graph.operands(parameters).iter().copied() {
                    if matches!(graph.expr(parameter), Some(SigExpr::ContextualParameter(_))) {
                        return Err(semantics.missing_signature_diagnostic(contextual_declaration));
                    }
                    resolved_parameters.push(evaluate_expression(
                        semantics, owner, parameter, graph, demand, memo, computing,
                    )?);
                }
                semantics.enter_deferred_body(contextual_declaration);
                let result =
                    evaluate_expression(semantics, owner, result, graph, demand, memo, computing);
                semantics.exit_deferred_body(contextual_declaration);
                let result = result?;
                return semantics.make_contextual_function_type(
                    ContextualFunctionSite {
                        declaration: contextual_declaration,
                        argument: origin,
                    },
                    &resolved_parameters,
                    result,
                    0,
                    false,
                    suspend,
                );
            };
            let TyKind::Fun(expected) = expected.get().non_null().kind() else {
                return Err(semantics.missing_signature_diagnostic(contextual_declaration));
            };
            let value_start = expected.context_count.min(expected.params.len())
                + usize::from(expected.has_receiver);
            let expected_values = &expected.params[value_start.min(expected.params.len())..];
            if !literal_takes_shape(expected, parameters.len as usize, implicit_it) {
                return Err(semantics.missing_signature_diagnostic(contextual_declaration));
            }
            let mut actual_values = Vec::new();
            for (index, parameter) in graph.operands(parameters).iter().copied().enumerate() {
                let expected_value = expected_values.get(index).copied();
                let actual = match graph.expr(parameter) {
                    Some(SigExpr::ImplicitIt { .. }) => {
                        let decision = match expected_value {
                            Some(value) => {
                                ImplicitItDecision::Own(ResolvedTy::new(value).map_err(|_| {
                                    semantics.missing_signature_diagnostic(contextual_declaration)
                                })?)
                            }
                            None => ImplicitItDecision::without_own(parameter, result, graph),
                        };
                        let own = matches!(decision, ImplicitItDecision::Own(_));
                        let recorded = record_implicit_it(parameter, decision, graph, memo);
                        match recorded {
                            Some(ty) if own => ty,
                            _ => continue,
                        }
                    }
                    Some(SigExpr::ContextualParameter(declaration)) => {
                        let Some(expected_value) = expected_value else {
                            continue;
                        };
                        let expected_value = ResolvedTy::new(expected_value)
                            .map_err(|_| semantics.missing_signature_diagnostic(declaration))?;
                        memo.insert(parameter, expected_value);
                        expected_value
                    }
                    _ => evaluate_expression(
                        semantics, owner, parameter, graph, demand, memo, computing,
                    )?,
                };
                actual_values.push(actual);
            }
            let contextual_receiver = expected
                .has_receiver
                .then(|| expected.params.get(expected.context_count).copied())
                .flatten()
                .map(ResolvedTy::new)
                .transpose()
                .map_err(|_| semantics.missing_signature_diagnostic(contextual_declaration))?;
            if let (Some(node), Some(receiver)) = (labeled_receiver, contextual_receiver) {
                memo.insert(node, receiver);
            }
            let scoped_inputs = expected
                .params
                .iter()
                .copied()
                .map(ResolvedTy::new)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| semantics.missing_signature_diagnostic(contextual_declaration))?;
            let contextual_count = expected.context_count.min(scoped_inputs.len());
            let contextual_receivers = &scoped_inputs[..contextual_count];
            let expected_result = ResolvedTy::new(expected.ret)
                .map_err(|_| semantics.missing_signature_diagnostic(contextual_declaration))?;
            let deferred_body = !expectation.inline_eager;
            semantics.enter_contextual_function(
                contextual_declaration,
                &scoped_inputs,
                contextual_receivers,
                contextual_receiver,
            );
            if deferred_body {
                semantics.enter_deferred_body(contextual_declaration);
            }
            // The body's calls are inferred against this return. A constructor or return-only
            // generic (`HashMap()`, `mutableMapOf()`) has no argument evidence; without the
            // expectation it defaults its type arguments and then fails the subtype check with
            // no source diagnostic. `Unit` is coercion, not an expected value type, and an open
            // type parameter is not yet a concrete expectation.
            let thread_expected =
                expected_result.get() != Ty::Unit && !expected_result.get().mentions_ty_param();
            let evaluated_result = if thread_expected {
                let mut sub_evaluation = ExpressionEvaluation {
                    owner,
                    graph,
                    demand,
                    memo,
                    computing,
                };
                match evaluate_expression_with_expected(
                    semantics,
                    result,
                    expected_result,
                    &mut sub_evaluation,
                ) {
                    Some(evaluated) => evaluated,
                    None => evaluate_expression(
                        semantics, owner, result, graph, demand, memo, computing,
                    ),
                }
            } else {
                evaluate_expression(semantics, owner, result, graph, demand, memo, computing)
            };
            // A tail whose expectation still names this builder frame's variables is typed once,
            // on its own: its type is a lower bound of those variables, which the frame solves
            // from the whole body. The tail then publishes the frame's solution, as kotlinc
            // completes the postponed call once its variables are fixed.
            let evaluated_result = match evaluated_result {
                Ok(tail) if !thread_expected && expected_result.get() != Ty::Unit => Ok(semantics
                    .contextual_function_result(contextual_declaration, tail, expected_result)
                    .ok()
                    .and_then(|_| {
                        semantics.solved_scoped_expectation(contextual_declaration, expected_result)
                    })
                    .unwrap_or(tail)),
                evaluated => evaluated,
            };
            // The result is related to the expected one while the lambda's constraint frame is
            // still active: a discarded tail typed by a postponed variable constrains it to `Unit`.
            let result = match evaluated_result {
                Ok(result) => semantics.contextual_function_result(
                    contextual_declaration,
                    result,
                    expected_result,
                ),
                // A `Unit`-coerced lambda discards its tail expression just like a sequence's
                // earlier statement effects: non-recursive body failures belong to body checking
                // and do not stop the lambda from having type `(...) -> Unit`, while a recursive
                // read of an in-progress declaration remains a signature cycle.
                Err(failure)
                    if expected_result.get() == Ty::Unit
                        && failure.in_progress_declaration().is_none() =>
                {
                    Ok(expected_result)
                }
                Err(failure) => Err(failure),
            };
            if deferred_body {
                semantics.exit_deferred_body(contextual_declaration);
            }
            semantics.exit_contextual_function(
                contextual_declaration,
                contextual_count + usize::from(contextual_receiver.is_some()),
            );
            let result = result?;
            let mut complete_parameters = expected.params[..value_start].to_vec();
            complete_parameters.extend(actual_values.iter().map(|parameter| parameter.get()));
            let complete_parameters = complete_parameters
                .into_iter()
                .map(ResolvedTy::new)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| semantics.missing_signature_diagnostic(DeclarationId::from_raw(0)))?;
            semantics.make_contextual_function_type(
                ContextualFunctionSite {
                    declaration: contextual_declaration,
                    argument: origin,
                },
                &complete_parameters,
                result,
                expected.context_count as u32,
                expected.has_receiver,
                suspend || expected.suspend,
            )
        }

        /// Type `value`, a part of `argument`, so that every function literal it can yield is
        /// materialized against the argument's parameter. Anything else keeps the parameter as
        /// its expected type.
        fn materialize_yielded_functions<'a, S: SignatureSemantics>(
            semantics: &S,
            argument: &SigCallArgument,
            value: SigExprId,
            expectation: &SigCallArgumentExpectation,
            evaluation: &mut ExpressionEvaluation<'a, '_>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            let graph = evaluation.graph;
            if graph.yielded_contextual_function(value).is_none() {
                if let Some(evaluated) = expectation.ty.and_then(|expected| {
                    evaluate_expression_with_expected(semantics, value, expected, evaluation)
                }) {
                    return evaluated;
                }
            }
            match graph.expr(value) {
                Some(SigExpr::ContextualFunction { .. }) => {
                    let part = SigCallArgument { value, ..*argument };
                    materialize_argument(semantics, &part, expectation, evaluation)
                        .map(|materialized| materialized.ty)
                }
                Some(SigExpr::Join {
                    operands,
                    scope,
                    origin,
                }) if graph.yielded_contextual_function(value).is_some() => {
                    let branches = graph
                        .operands(operands)
                        .iter()
                        .map(|&operand| {
                            materialize_yielded_functions(
                                semantics,
                                argument,
                                operand,
                                expectation,
                                evaluation,
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let scope = graph
                        .scope(scope)
                        .expect("a signature join scope must belong to its graph");
                    semantics.least_upper_bound(scope, origin, &branches)
                }
                Some(SigExpr::Sequence { effects, result }) => {
                    // Statements are effects, as when the sequence is checked under an
                    // expected type: the body check reports their failures.
                    for effect in graph.operands(effects).to_vec() {
                        let _ = evaluate_expression(
                            semantics,
                            evaluation.owner,
                            effect,
                            graph,
                            evaluation.demand,
                            evaluation.memo,
                            evaluation.computing,
                        );
                    }
                    materialize_yielded_functions(
                        semantics,
                        argument,
                        result,
                        expectation,
                        evaluation,
                    )
                }
                Some(SigExpr::MutableLocalFlow { current, .. }) => materialize_yielded_functions(
                    semantics,
                    argument,
                    current,
                    expectation,
                    evaluation,
                ),
                Some(SigExpr::NonNullable(base) | SigExpr::NotNullOperator(base)) => {
                    let part = materialize_yielded_functions(
                        semantics,
                        argument,
                        base,
                        expectation,
                        evaluation,
                    )?;
                    semantics.make_non_nullable(part)
                }
                _ => evaluate_expression(
                    semantics,
                    evaluation.owner,
                    value,
                    graph,
                    evaluation.demand,
                    evaluation.memo,
                    evaluation.computing,
                ),
            }
        }

        /// Materialize one productive postponed argument. A provisional contextualization may
        /// fail because another argument has not published its constraints yet; keep that probe
        /// postponed and try the remaining candidates before reporting the first stable failure.
        fn materialize_next_postponed<'a, S: SignatureSemantics>(
            semantics: &S,
            probes: &mut [SigCallArgumentProbe<'a>],
            materialized: &mut [Option<ResolvedSigCallArgument<'a>>],
            scheduler: &mut postponed_arguments::Scheduler,
            arguments: &'a [SigCallArgument],
            expectations: &[SigCallArgumentExpectation],
            evaluation: ExpressionEvaluation<'a, '_>,
        ) -> Result<(), DiagnosticId> {
            let ExpressionEvaluation {
                owner,
                graph,
                demand,
                memo,
                computing,
            } = evaluation;
            let mut first_failure = None;
            for index in postponed_arguments::argument_order(probes, expectations, arguments, graph)
            {
                let expectation = expectations.get(index).cloned().unwrap_or_default();
                if !scheduler.has_cross_argument_refinement() {
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    match materialize_argument(
                        semantics,
                        &arguments[index],
                        &expectation,
                        &mut sub_evaluation,
                    ) {
                        Ok(resolved) => {
                            probes[index] = SigCallArgumentProbe::Typed(resolved);
                            materialized[index] = Some(resolved);
                            scheduler.record(index, expectation.ty, Vec::new());
                            return Ok(());
                        }
                        Err(failure) => {
                            first_failure.get_or_insert(failure);
                            continue;
                        }
                    }
                }
                match postponed_arguments::transactional(
                    semantics,
                    memo,
                    computing,
                    |memo, computing| {
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        materialize_argument(
                            semantics,
                            &arguments[index],
                            &expectation,
                            &mut sub_evaluation,
                        )
                    },
                ) {
                    Ok((resolved, memo_entries)) => {
                        probes[index] = SigCallArgumentProbe::Typed(resolved);
                        materialized[index] = Some(resolved);
                        scheduler.record(index, expectation.ty, memo_entries);
                        return Ok(());
                    }
                    Err(failure) => {
                        first_failure.get_or_insert(failure);
                    }
                }
            }
            Err(first_failure.expect("a postponed-argument loop must retain a postponed probe"))
        }

        /// Re-evaluate the first postponed argument whose selected callable has now specialized
        /// its expectation. Keeping the old `Typed` probe would preserve a body result computed
        /// through a type-parameter bound even after another argument fixed the concrete input.
        /// One refresh per round lets selection observe each new contribution before deciding
        /// whether another argument changed, and therefore terminates when every expectation is
        /// identical to the one that produced its current probe.
        fn refresh_materialized_postponed<'a, S: SignatureSemantics>(
            semantics: &S,
            probes: &mut [SigCallArgumentProbe<'a>],
            materialized: &mut [Option<ResolvedSigCallArgument<'a>>],
            scheduler: &mut postponed_arguments::Scheduler,
            arguments: &'a [SigCallArgument],
            expectations: &[SigCallArgumentExpectation],
            evaluation: ExpressionEvaluation<'a, '_>,
        ) -> Result<bool, DiagnosticId> {
            let ExpressionEvaluation {
                owner,
                graph,
                demand,
                memo,
                computing,
            } = evaluation;
            let Some(index) = scheduler.refresh_candidate(materialized, expectations) else {
                return Ok(false);
            };
            let expectation = expectations.get(index).cloned().unwrap_or_default();
            scheduler.invalidate(index, memo);
            let (resolved, memo_entries) = postponed_arguments::transactional(
                semantics,
                memo,
                computing,
                |memo, computing| {
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    materialize_argument(
                        semantics,
                        &arguments[index],
                        &expectation,
                        &mut sub_evaluation,
                    )
                },
            )?;
            probes[index] = SigCallArgumentProbe::Typed(resolved);
            materialized[index] = Some(resolved);
            scheduler.record(index, expectation.ty, memo_entries);
            Ok(true)
        }

        fn evaluate_callable_reference<S: SignatureSemantics>(
            semantics: &S,
            expression: SigExprId,
            expected: &SigCallArgumentExpectation,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            let owner = evaluation.owner;
            let graph = evaluation.graph;
            let demand = &mut *evaluation.demand;
            let memo = &mut *evaluation.memo;
            let computing = &mut *evaluation.computing;
            match graph.expr(expression) {
                Some(SigExpr::CallableReference(target)) => {
                    let selection = graph
                        .callable_selection(target)
                        .expect("a deferred callable-reference selection must belong to its graph");
                    let scope = graph
                        .scope(selection.scope)
                        .expect("a deferred callable-reference scope must belong to its graph");
                    let spelling = graph
                        .name(selection.spelling)
                        .expect("a deferred callable-reference spelling must belong to its graph");
                    semantics.select_callable_reference(
                        scope,
                        spelling,
                        selection.origin,
                        expected,
                        demand,
                    )
                }
                Some(SigExpr::BoundCallableReference {
                    receiver,
                    classifier,
                    scope: reference_scope,
                    root,
                    target,
                }) => {
                    let use_value = match (classifier, root) {
                        (Some(_), Some(root)) => {
                            let scope = graph.scope(reference_scope).expect(
                                "a qualified callable-reference scope must belong to its graph",
                            );
                            let root = graph.name(root).expect(
                                "a qualified callable-reference root must belong to its graph",
                            );
                            let selection = graph.callable_selection(target).expect(
                                "a deferred bound callable-reference selection must belong to its graph",
                            );
                            let target_spelling = graph.name(selection.spelling).expect(
                                "a deferred bound callable-reference spelling must belong to its graph",
                            );
                            semantics.callable_reference_receiver_is_value(
                                scope,
                                root,
                                target_spelling,
                            )?
                        }
                        (None, None) => true,
                        (Some(_), None) | (None, Some(_)) => unreachable!(
                            "callable-reference classifier and root must travel together"
                        ),
                    };
                    let (receiver, use_value) = if use_value {
                        (
                            evaluate_expression(
                                semantics, owner, receiver, graph, demand, memo, computing,
                            )?,
                            true,
                        )
                    } else {
                        let candidate = classifier.expect("a classifier candidate must exist");
                        match evaluate_expression(
                            semantics, owner, candidate, graph, demand, memo, computing,
                        ) {
                            Ok(resolved) => (resolved, false),
                            Err(_) => (
                                evaluate_expression(
                                    semantics, owner, receiver, graph, demand, memo, computing,
                                )?,
                                true,
                            ),
                        }
                    };
                    let selection = graph.callable_selection(target).expect(
                        "a deferred bound callable-reference selection must belong to its graph",
                    );
                    let scope = graph.scope(selection.scope).expect(
                        "a deferred bound callable-reference scope must belong to its graph",
                    );
                    let spelling = graph.name(selection.spelling).expect(
                        "a deferred bound callable-reference spelling must belong to its graph",
                    );
                    semantics.select_bound_callable_reference(
                        scope,
                        spelling,
                        selection.origin,
                        receiver,
                        !use_value,
                        expected,
                        demand,
                    )
                }
                _ => Err(semantics.missing_signature_diagnostic(DeclarationId::from_raw(0))),
            }
        }

        /// Mutable graph-walk state shared by recursive expression evaluation. The graph borrow
        /// outlives each short mutable reborrow of the demand and memoization state.
        struct ExpressionEvaluation<'graph, 'state> {
            owner: DeclarationId,
            graph: &'graph SignatureGraph,
            demand: &'state mut dyn FnMut(DeclarationId) -> Result<ResolvedSignature, DiagnosticId>,
            memo: &'state mut HashMap<SigExprId, ResolvedTy>,
            computing: &'state mut crate::fx_hash::HashSet<SigExprId>,
        }

        /// Whether `expression` is a call that passes a lambda literal.
        fn call_with_postponed_lambda(expression: SigExprId, graph: &SignatureGraph) -> bool {
            let arguments = match graph.expr(expression) {
                Some(SigExpr::Call { arguments, .. } | SigExpr::MemberCall { arguments, .. }) => {
                    arguments
                }
                _ => return false,
            };
            graph
                .call_arguments(arguments)
                .iter()
                .any(|argument| graph.yielded_contextual_function(argument.value).is_some())
        }

        /// Whether an outer parameter expectation can reach a call only through a result wrapper.
        /// Evaluating such an argument eagerly would reject its inner generic call before the
        /// enclosing callable can supply that expectation (`consume(value?.choose { ... })`).
        fn wrapped_contextual_call(expression: SigExprId, graph: &SignatureGraph) -> bool {
            match graph.expr(expression) {
                Some(
                    SigExpr::Nullable(base)
                    | SigExpr::NonNullable(base)
                    | SigExpr::NotNullOperator(base),
                ) => match graph.expr(base) {
                    Some(SigExpr::Call { .. } | SigExpr::MemberCall { .. }) => true,
                    Some(
                        SigExpr::Nullable(_)
                        | SigExpr::NonNullable(_)
                        | SigExpr::NotNullOperator(_),
                    ) => wrapped_contextual_call(base, graph),
                    _ => false,
                },
                _ => false,
            }
        }

        /// Whether an argument's type is the result of a call, directly or through the branches of
        /// a conditional, so that the enclosing parameter may still fix the variables it leaves open.
        fn call_result(expression: SigExprId, graph: &SignatureGraph) -> bool {
            match graph.expr(expression) {
                Some(SigExpr::Call { .. } | SigExpr::MemberCall { .. }) => true,
                Some(SigExpr::Join { operands, .. }) => graph
                    .operands(operands)
                    .iter()
                    .any(|&operand| call_result(operand, graph)),
                _ => false,
            }
        }

        fn evaluate_call<S: SignatureSemantics>(
            semantics: &S,
            target: DeferredCallableSelectionId,
            arguments: CallArgumentRange,
            qualified: Option<QualifiedCallCoordinateId>,
            forced_result_constraint: Option<SignatureCallResultConstraint>,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            let owner = evaluation.owner;
            let graph = evaluation.graph;
            let demand = &mut *evaluation.demand;
            let memo = &mut *evaluation.memo;
            let computing = &mut *evaluation.computing;
            let selection = graph
                .callable_selection(target)
                .expect("a deferred callable selection must belong to its graph");
            let scope = graph
                .scope(selection.scope)
                .expect("a deferred callable scope must belong to its graph");
            let result_constraint = match (forced_result_constraint, selection.expected) {
                (Some(result_constraint), _) => Some(result_constraint),
                (None, Some(expected)) => {
                    Some(SignatureCallResultConstraint::Direct(evaluate_expression(
                        semantics, owner, expected, graph, demand, memo, computing,
                    )?))
                }
                (None, None) => None,
            };
            let expected = result_constraint.map(SignatureCallResultConstraint::expected);
            if let Some(qualified) = qualified.map(|qualified| {
                graph
                    .qualified_call_coordinate(qualified)
                    .expect("a qualified call coordinate must belong to its graph")
            }) {
                let root = graph
                    .name(qualified.root)
                    .expect("a qualified call root must belong to its graph");
                let first_selector = graph
                    .name(qualified.first_selector)
                    .expect("a qualified call selector must belong to its graph");
                if semantics.qualified_call_receiver_is_value(scope, root, first_selector)? {
                    return evaluate_member_call(
                        semantics,
                        qualified.receiver,
                        qualified.member,
                        arguments,
                        qualified.origin,
                        result_constraint,
                        ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        },
                    );
                }
            }
            let qualified = qualified.is_some();
            let spelling = graph
                .name(selection.spelling)
                .expect("a deferred callable spelling must belong to its graph");
            let mut resolved_type_arguments = Vec::new();
            for argument in graph.operands(selection.type_arguments).iter().copied() {
                resolved_type_arguments.push(evaluate_expression(
                    semantics, owner, argument, graph, demand, memo, computing,
                )?);
            }
            let call_arguments = graph.call_arguments(arguments);
            let mut probes = call_arguments
                .iter()
                .map(|argument| {
                    argument_probe(semantics, owner, argument, graph, demand, memo, computing)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut postponed_scheduler = postponed_arguments::Scheduler::new(&probes);

            // Postponed arguments in one call form a constraint system, not an evaluation-order
            // dependency. A later lambda whose input is already concrete can determine a type
            // variable needed by an earlier lambda (`toRoot = { ... }, toDomain = { ... }`).
            // Materialize concrete-input postponed arguments first and ask the selected callable
            // declaration to specialize the remaining expectations after each contribution. The
            // final argument vector still retains source order; this only orders temporary
            // signature constraints.
            let mut materialized = vec![None; call_arguments.len()];
            while probes.iter().any(|probe| {
                matches!(
                    probe,
                    SigCallArgumentProbe::PostponedLambda { .. }
                        | SigCallArgumentProbe::PostponedCallableReference { .. }
                )
            }) {
                let expectations = semantics.call_argument_expectations(
                    scope,
                    spelling,
                    selection.lexical_classifier,
                    selection.origin,
                    &probes,
                    &resolved_type_arguments,
                    selection.trailing_lambda,
                    qualified,
                    false,
                    expected,
                    demand,
                )?;
                materialize_next_postponed(
                    semantics,
                    &mut probes,
                    &mut materialized,
                    &mut postponed_scheduler,
                    call_arguments,
                    &expectations,
                    ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )?;
            }

            let expectations = loop {
                let expectations = semantics.call_argument_expectations(
                    scope,
                    spelling,
                    selection.lexical_classifier,
                    selection.origin,
                    &probes,
                    &resolved_type_arguments,
                    selection.trailing_lambda,
                    qualified,
                    postponed_scheduler.requires_typed_expectations(),
                    expected,
                    demand,
                )?;
                if !refresh_materialized_postponed(
                    semantics,
                    &mut probes,
                    &mut materialized,
                    &mut postponed_scheduler,
                    call_arguments,
                    &expectations,
                    ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )? {
                    break expectations;
                }
            };
            let mut resolved_arguments = Vec::new();
            for (index, argument) in call_arguments.iter().enumerate() {
                resolved_arguments.push(match materialized[index] {
                    Some(argument) => argument,
                    None => {
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        with_nested_result_variables(
                            semantics,
                            scope,
                            call_result(argument.value, graph),
                            materialize_argument(
                                semantics,
                                argument,
                                &expectations.get(index).cloned().unwrap_or_default(),
                                &mut sub_evaluation,
                            )?,
                        )?
                    }
                });
            }
            semantics.select_call(
                scope,
                spelling,
                selection.lexical_classifier,
                selection.origin,
                &resolved_arguments,
                &resolved_type_arguments,
                selection.trailing_lambda,
                qualified,
                expected,
                demand,
            )
        }

        fn evaluate_expression_with_expected<S: SignatureSemantics>(
            semantics: &S,
            expression: SigExprId,
            expected: ResolvedTy,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Option<Result<ResolvedTy, DiagnosticId>> {
            evaluate_expression_with_result_constraint(
                semantics,
                expression,
                SignatureCallResultConstraint::Direct(expected),
                evaluation,
            )
        }

        fn evaluate_expression_with_result_constraint<S: SignatureSemantics>(
            semantics: &S,
            expression: SigExprId,
            result_constraint: SignatureCallResultConstraint,
            evaluation: &mut ExpressionEvaluation<'_, '_>,
        ) -> Option<Result<ResolvedTy, DiagnosticId>> {
            let owner = evaluation.owner;
            let graph = evaluation.graph;
            let demand = &mut *evaluation.demand;
            let memo = &mut *evaluation.memo;
            let computing = &mut *evaluation.computing;
            let expected = result_constraint.expected();
            match graph.expr(expression)? {
                SigExpr::IntegerLiteral(value) => {
                    let natural = ResolvedTy::new(Ty::Int)
                        .expect("the built-in Int literal type is always publishable");
                    Some(Ok(semantics
                        .adapted_integer_constant_branch(
                            natural,
                            IntegerConstant::Signed(value),
                            expected,
                        )
                        .unwrap_or(natural)))
                }
                SigExpr::UnsignedIntegerLiteral(value) => {
                    let natural = ResolvedTy::new(Ty::UInt)
                        .expect("the built-in UInt literal type is always publishable");
                    Some(Ok(semantics
                        .adapted_integer_constant_branch(
                            natural,
                            IntegerConstant::Unsigned(value),
                            expected,
                        )
                        .unwrap_or(natural)))
                }
                SigExpr::Call {
                    target,
                    arguments,
                    qualified,
                } => Some(evaluate_call(
                    semantics,
                    target,
                    arguments,
                    qualified,
                    Some(result_constraint),
                    &mut ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )),
                SigExpr::MemberCall {
                    receiver,
                    target,
                    arguments,
                    origin,
                } => Some(evaluate_member_call(
                    semantics,
                    receiver,
                    target,
                    arguments,
                    origin,
                    Some(result_constraint),
                    ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )),
                SigExpr::NonNullable(base) | SigExpr::NotNullOperator(base) => {
                    let operand_expected = match semantics.make_nullable(expected) {
                        Ok(expected) => expected,
                        Err(error) => return Some(Err(error)),
                    };
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    evaluate_expression_with_expected(
                        semantics,
                        base,
                        operand_expected,
                        &mut sub_evaluation,
                    )
                    .map(|result| result.and_then(|result| semantics.make_non_nullable(result)))
                }
                SigExpr::Nullable(base) => {
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    evaluate_expression_with_result_constraint(
                        semantics,
                        base,
                        result_constraint.safe_lifted(),
                        &mut sub_evaluation,
                    )
                    .map(|result| result.and_then(|result| semantics.make_nullable(result)))
                }
                SigExpr::Sequence { effects, result } => {
                    // Statements are effects. A signature-time failure there is not fatal:
                    // `it.resume(Unit)` inside `suspendCoroutineUninterceptedOrReturn` is not
                    // applicable until the continuation's type variable is solved, and the body
                    // check reports it. Only the result is inferred under the expected return.
                    for effect in graph.operands(effects).iter().copied() {
                        let _ = evaluate_expression(
                            semantics, owner, effect, graph, demand, memo, computing,
                        );
                    }
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    Some(
                        evaluate_expression_with_result_constraint(
                            semantics,
                            result,
                            result_constraint,
                            &mut sub_evaluation,
                        )
                        .unwrap_or_else(|| {
                            evaluate_expression(
                                semantics, owner, result, graph, demand, memo, computing,
                            )
                        }),
                    )
                }
                SigExpr::MutableLocalFlow { current, declared } => Some(
                    evaluate_expression(semantics, owner, declared, graph, demand, memo, computing)
                        .and_then(|_| {
                            let mut sub_evaluation = ExpressionEvaluation {
                                owner,
                                graph,
                                demand,
                                memo,
                                computing,
                            };
                            evaluate_expression_with_result_constraint(
                                semantics,
                                current,
                                result_constraint,
                                &mut sub_evaluation,
                            )
                            .unwrap_or_else(|| {
                                evaluate_expression(
                                    semantics, owner, current, graph, demand, memo, computing,
                                )
                            })
                        }),
                ),
                SigExpr::ScopedReceiver {
                    receiver,
                    result,
                    scope,
                } => Some((|| {
                    let receiver = evaluate_expression(
                        semantics, owner, receiver, graph, demand, memo, computing,
                    )?;
                    let scope = graph
                        .scope(scope)
                        .expect("a scoped receiver must retain its declaration scope");
                    semantics.enter_scoped_receiver(scope.owner, receiver);
                    let mut sub_evaluation = ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    };
                    let evaluated = evaluate_expression_with_result_constraint(
                        semantics,
                        result,
                        result_constraint,
                        &mut sub_evaluation,
                    )
                    .unwrap_or_else(|| {
                        evaluate_expression(
                            semantics, owner, result, graph, demand, memo, computing,
                        )
                    });
                    semantics.exit_scoped_receiver(scope.owner);
                    evaluated
                })()),
                // A literal another literal returns takes its receiver and parameters from the
                // expected function type, as one passed directly does.
                SigExpr::ContextualFunction {
                    parameters,
                    implicit_it,
                    ..
                } => match expected.get().non_null().kind() {
                    TyKind::Fun(shape)
                        if literal_takes_shape(shape, parameters.len as usize, implicit_it) =>
                    {
                        Some(materialize_function_literal(
                            semantics,
                            expression,
                            &SigCallArgumentExpectation::deferred(Some(expected)),
                            &mut ExpressionEvaluation {
                                owner,
                                graph,
                                demand,
                                memo,
                                computing,
                            },
                        ))
                    }
                    _ => None,
                },
                // Each branch is checked under the same expected type the join itself was given
                // (`if (c) HashMap() else hashMapOf()` inside `() -> MutableMap<K, V>`). The
                // sibling fixed point in ordinary evaluation does not see that outer expectation.
                SigExpr::Join {
                    operands,
                    scope,
                    origin,
                } => Some((|| {
                    let operand_expressions = graph.operands(operands).to_vec();
                    let mut resolved_operands = Vec::with_capacity(operand_expressions.len());
                    for operand in operand_expressions {
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        let evaluated = match evaluate_expression_with_result_constraint(
                            semantics,
                            operand,
                            result_constraint,
                            &mut sub_evaluation,
                        ) {
                            Some(evaluated) => evaluated?,
                            None => evaluate_expression(
                                semantics, owner, operand, graph, demand, memo, computing,
                            )?,
                        };
                        resolved_operands.push(evaluated);
                    }
                    let scope = graph
                        .scope(scope)
                        .expect("a signature join scope must belong to its graph");
                    semantics.least_upper_bound(scope, origin, &resolved_operands)
                })()),
                _ => None,
            }
        }

        /// A member call, under the expectation the graph recorded for it or an override supplied
        /// by an enclosing argument position (`repo.delete(scope.any())` hands `String` down).
        fn evaluate_member_call<S: SignatureSemantics>(
            semantics: &S,
            receiver: SigExprId,
            target: DeferredMemberSelectionId,
            arguments: CallArgumentRange,
            origin: OriginId,
            result_constraint_override: Option<SignatureCallResultConstraint>,
            evaluation: ExpressionEvaluation<'_, '_>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            let ExpressionEvaluation {
                owner,
                graph,
                demand,
                memo,
                computing,
            } = evaluation;
            let receiver =
                evaluate_expression(semantics, owner, receiver, graph, demand, memo, computing)?;
            let selection = graph
                .member_selection(target)
                .expect("a deferred member-call selection must belong to its graph");
            debug_assert_eq!(selection.origin, origin);
            let scope = graph
                .scope(selection.scope)
                .expect("a deferred member-call scope must belong to its graph");
            let spelling = graph
                .name(selection.spelling)
                .expect("a deferred member-call spelling must belong to its graph");
            let mut resolved_type_arguments = Vec::new();
            for argument in graph.operands(selection.type_arguments).iter().copied() {
                resolved_type_arguments.push(evaluate_expression(
                    semantics, owner, argument, graph, demand, memo, computing,
                )?);
            }
            let result_constraint = match (result_constraint_override, selection.expected) {
                (Some(result_constraint), _) => Some(result_constraint),
                (None, Some(expected)) => {
                    Some(SignatureCallResultConstraint::Direct(evaluate_expression(
                        semantics, owner, expected, graph, demand, memo, computing,
                    )?))
                }
                (None, None) => None,
            };
            let call_arguments = graph.call_arguments(arguments);
            let mut probes = call_arguments
                .iter()
                .map(|argument| {
                    argument_probe(semantics, owner, argument, graph, demand, memo, computing)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut postponed_scheduler = postponed_arguments::Scheduler::new(&probes);
            // A later lambda can establish the input of an earlier source argument. Recompute the
            // selected member's shapes after every materialized contribution, exactly as for a
            // receiver-less call above; one expectation snapshot would freeze the earlier lambda
            // against an unresolved formal.
            let mut materialized = vec![None; call_arguments.len()];
            while probes.iter().any(|probe| {
                matches!(
                    probe,
                    SigCallArgumentProbe::PostponedLambda { .. }
                        | SigCallArgumentProbe::PostponedCallableReference { .. }
                )
            }) {
                let expectations = semantics.member_call_argument_expectations(
                    scope,
                    spelling,
                    origin,
                    receiver,
                    &probes,
                    &resolved_type_arguments,
                    selection.trailing_lambda,
                    false,
                    result_constraint,
                    demand,
                )?;
                materialize_next_postponed(
                    semantics,
                    &mut probes,
                    &mut materialized,
                    &mut postponed_scheduler,
                    call_arguments,
                    &expectations,
                    ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )?;
            }
            let expectations = loop {
                let expectations = semantics.member_call_argument_expectations(
                    scope,
                    spelling,
                    origin,
                    receiver,
                    &probes,
                    &resolved_type_arguments,
                    selection.trailing_lambda,
                    postponed_scheduler.requires_typed_expectations(),
                    result_constraint,
                    demand,
                )?;
                if !refresh_materialized_postponed(
                    semantics,
                    &mut probes,
                    &mut materialized,
                    &mut postponed_scheduler,
                    call_arguments,
                    &expectations,
                    ExpressionEvaluation {
                        owner,
                        graph,
                        demand,
                        memo,
                        computing,
                    },
                )? {
                    break expectations;
                }
            };
            let mut resolved_arguments = Vec::new();
            for (index, argument) in call_arguments.iter().enumerate() {
                resolved_arguments.push(match materialized[index] {
                    Some(argument) => argument,
                    None => {
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        with_nested_result_variables(
                            semantics,
                            scope,
                            call_result(argument.value, graph),
                            materialize_argument(
                                semantics,
                                argument,
                                &expectations.get(index).cloned().unwrap_or_default(),
                                &mut sub_evaluation,
                            )?,
                        )?
                    }
                });
            }
            let selected = semantics.select_member_call(
                scope,
                spelling,
                origin,
                receiver,
                &resolved_arguments,
                &resolved_type_arguments,
                selection.trailing_lambda,
                result_constraint,
                demand,
            )?;
            if let Some(effect) = selected
                .declaration
                .and_then(|declaration| graph.local_effect(declaration))
            {
                semantics.enter_scoped_receiver(scope.owner, receiver);
                let evaluated = evaluate_expression(
                    semantics,
                    owner,
                    effect.result,
                    graph,
                    demand,
                    memo,
                    computing,
                );
                semantics.exit_scoped_receiver(scope.owner);
                let effect_result = evaluated?;
                Ok(if effect.determines_result {
                    effect_result
                } else {
                    selected
                        .ty
                        .ok_or_else(|| semantics.missing_signature_diagnostic(scope.owner))?
                })
            } else {
                selected
                    .ty
                    .ok_or_else(|| semantics.missing_signature_diagnostic(scope.owner))
            }
        }

        fn class_literal_classifier_spelling(
            graph: &SignatureGraph,
            expression: SigExprId,
        ) -> Option<String> {
            match graph.expr(expression)? {
                SigExpr::Type { syntax, .. } => Some(graph.transient_type_ref(syntax)?.name),
                SigExpr::Nullable(inner)
                | SigExpr::NonNullable(inner)
                | SigExpr::NotNullOperator(inner) => {
                    class_literal_classifier_spelling(graph, inner)
                }
                _ => None,
            }
        }

        /// Record the `it` an arrow-less literal's reads name. Returns the recorded type.
        fn record_implicit_it(
            read: SigExprId,
            decision: ImplicitItDecision,
            graph: &SignatureGraph,
            memo: &mut HashMap<SigExprId, ResolvedTy>,
        ) -> Option<ResolvedTy> {
            let Some(SigExpr::ImplicitIt {
                parameter,
                enclosing,
            }) = graph.expr(read)
            else {
                return None;
            };
            memo.remove(&read);
            memo.remove(&parameter);
            let recorded = match (decision, enclosing) {
                (ImplicitItDecision::Own(own), _) => Some(own),
                // The enclosing literal is evaluated first and recorded its own decision; when
                // that literal has no `it` either, this read names none.
                (ImplicitItDecision::Enclosing, Some(enclosing)) => memo.get(&enclosing).copied(),
                (ImplicitItDecision::Enclosing | ImplicitItDecision::Unread, _) => None,
            };
            if let Some(ty) = recorded {
                memo.insert(parameter, ty);
                memo.insert(read, ty);
            }
            recorded
        }

        fn evaluate_expression<S: SignatureSemantics>(
            semantics: &S,
            owner: DeclarationId,
            expression: SigExprId,
            graph: &SignatureGraph,
            demand: &mut SignatureDemand<'_>,
            memo: &mut HashMap<SigExprId, ResolvedTy>,
            computing: &mut crate::fx_hash::HashSet<SigExprId>,
        ) -> Result<ResolvedTy, DiagnosticId> {
            if let Some(ty) = memo.get(&expression).copied() {
                return Ok(ty);
            }
            assert!(
                computing.insert(expression),
                "a compact signature expression graph must be acyclic; declaration recursion uses DeclarationType"
            );
            let node = graph
                .expr(expression)
                .expect("a signature expression id must belong to its graph");
            // The nodes in progress are this walk's recursion depth. Pre-inference evaluates an
            // inferred body before any per-file check runs, so it probes the remaining stack at
            // the checker's cadence (see [`crate::wide_stack`]).
            let depth = computing.len();
            // Every `?` inside the arms must still leave the guard: a failed node is dropped by a
            // sequence effect and may be read again by the block's result.
            let mut frame = || -> Result<ResolvedTy, DiagnosticId> {
                if graph.written_type_application(expression).is_some() {
                    return semantics.resolve_written_type_application(
                        expression,
                        graph,
                        &mut |argument| {
                            evaluate_expression(
                                semantics, owner, argument, graph, demand, memo, computing,
                            )
                        },
                    );
                }
                match node {
                    SigExpr::Known(ty) => Ok(ty),
                    SigExpr::IntegerLiteral(_) => Ok(ResolvedTy::new(Ty::Int)
                        .expect("the built-in Int literal type is always publishable")),
                    SigExpr::UnsignedIntegerLiteral(_) => Ok(ResolvedTy::new(Ty::UInt)
                        .expect("the built-in UInt literal type is always publishable")),
                    SigExpr::DeclarationType(declaration) => {
                        demand(declaration).map(|signature| signature.result)
                    }
                    SigExpr::ClassifierType { declaration, scope } => {
                        let scope = graph
                            .scope(scope)
                            .expect("a classifier type must retain its declaration scope");
                        semantics.classifier_type(declaration, scope)
                    }
                    SigExpr::Parameter { declaration, index } => semantics
                        .declaration_parameters(declaration)?
                        .get(index as usize)
                        .copied()
                        .ok_or_else(|| semantics.missing_signature_diagnostic(declaration)),
                    SigExpr::Type {
                        syntax,
                        scope,
                        origin,
                    } => {
                        let scope = graph
                            .scope(scope)
                            .expect("a compact type expression must retain its declaration scope");
                        semantics.resolve_type(scope, origin, syntax, graph)
                    }
                    SigExpr::ContextualType {
                        expected,
                        syntax,
                        scope,
                        origin,
                    } => {
                        let expected = evaluate_expression(
                            semantics, owner, expected, graph, demand, memo, computing,
                        )?;
                        let scope = graph.scope(scope).expect(
                            "a contextual type expression must retain its declaration scope",
                        );
                        semantics.resolve_contextual_type(scope, origin, syntax, expected, graph)
                    }
                    SigExpr::RuntimeTypeOperand {
                        operand,
                        syntax,
                        scope,
                        origin,
                    } => {
                        let scope = graph
                            .scope(scope)
                            .expect("a runtime type operand must retain its declaration scope");
                        let mut operand = || {
                            evaluate_expression(
                                semantics, owner, operand, graph, demand, memo, computing,
                            )
                        };
                        semantics.resolve_runtime_type_operand(
                            scope,
                            origin,
                            syntax,
                            &mut operand,
                            graph,
                        )
                    }
                    SigExpr::Value(selection) => {
                        let selection = graph
                            .value_selection(selection)
                            .expect("a deferred value selection must belong to its graph");
                        let scope = graph
                            .scope(selection.scope)
                            .expect("a deferred value scope must belong to its graph");
                        let spelling = graph
                            .name(selection.spelling)
                            .expect("a deferred value spelling must belong to its graph");
                        let expected = match selection.expected {
                            Some(expected) => Some(evaluate_expression(
                                semantics, owner, expected, graph, demand, memo, computing,
                            )?),
                            None => None,
                        };
                        semantics.select_value(scope, spelling, selection.origin, expected, demand)
                    }
                    SigExpr::Call {
                        target,
                        arguments,
                        qualified,
                    } => evaluate_call(
                        semantics,
                        target,
                        arguments,
                        qualified,
                        None,
                        &mut ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        },
                    ),
                    SigExpr::CallableReference(target) => {
                        let selection = graph.callable_selection(target).expect(
                            "a deferred callable-reference selection must belong to its graph",
                        );
                        let expected = selection
                            .expected
                            .map(|expected| {
                                evaluate_expression(
                                    semantics, owner, expected, graph, demand, memo, computing,
                                )
                            })
                            .transpose()?;
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        evaluate_callable_reference(
                            semantics,
                            expression,
                            &SigCallArgumentExpectation::deferred(expected),
                            &mut sub_evaluation,
                        )
                    }
                    SigExpr::BoundCallableReference { target, .. } => {
                        let selection = graph.callable_selection(target).expect(
                        "a deferred bound callable-reference selection must belong to its graph",
                    );
                        let expected = selection
                            .expected
                            .map(|expected| {
                                evaluate_expression(
                                    semantics, owner, expected, graph, demand, memo, computing,
                                )
                            })
                            .transpose()?;
                        let mut sub_evaluation = ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        };
                        evaluate_callable_reference(
                            semantics,
                            expression,
                            &SigCallArgumentExpectation::deferred(expected),
                            &mut sub_evaluation,
                        )
                    }
                    SigExpr::ClassLiteral {
                        receiver,
                        classifier,
                        scope,
                        root,
                    } => {
                        let semantic_scope = graph
                            .scope(scope)
                            .expect("a class literal scope must belong to its graph");
                        let classifier_spelling = classifier.and_then(|classifier| {
                            class_literal_classifier_spelling(graph, classifier)
                        });
                        let use_value = match (classifier, root) {
                            (Some(_), Some(root)) => {
                                let root = graph
                                    .name(root)
                                    .expect("a class literal root must belong to its graph");
                                semantics.class_literal_receiver_is_value(semantic_scope, root)?
                            }
                            (None, None) => true,
                            (Some(_), None) | (None, Some(_)) => {
                                unreachable!(
                                    "class literal classifier and root must travel together"
                                )
                            }
                        };
                        let selected = if use_value {
                            receiver
                        } else {
                            classifier.expect("a classifier candidate must exist")
                        };
                        let selected = evaluate_expression(
                            semantics, owner, selected, graph, demand, memo, computing,
                        )?;
                        let classifier = if use_value {
                            None
                        } else {
                            let spelling = classifier_spelling.as_deref().unwrap_or_else(|| {
                                graph
                                    .name(root.expect(
                                        "an unbound class literal must retain its root spelling",
                                    ))
                                    .expect("a class literal root must belong to its graph")
                            });
                            Some((semantic_scope, spelling))
                        };
                        semantics.class_literal_type(selected, !use_value, classifier)
                    }
                    SigExpr::Member {
                        receiver,
                        lookup,
                        origin,
                    } => {
                        let selection = graph
                            .member_selection(lookup)
                            .expect("a deferred member selection must belong to its graph");
                        debug_assert_eq!(selection.origin, origin);
                        let scope = graph
                            .scope(selection.scope)
                            .expect("a deferred member scope must belong to its graph");
                        let spelling = graph
                            .name(selection.spelling)
                            .expect("a deferred member spelling must belong to its graph");
                        // `::property.isInitialized` is a compiler-defined operation on the selected
                        // `lateinit` DECLARATION, not an ordinary member of the reflective property's
                        // runtime type. Preserve that semantic selection in Pass 1 instead of reducing
                        // the reference to `KProperty*` and asking library lookup to rediscover it.
                        if spelling == "isInitialized" {
                            match graph.expr(receiver) {
                                Some(SigExpr::CallableReference(target)) => {
                                    let reference = graph.callable_selection(target).expect(
                                    "a deferred callable-reference selection must belong to its graph",
                                );
                                    let reference_scope = graph.scope(reference.scope).expect(
                                    "a deferred callable-reference scope must belong to its graph",
                                );
                                    let reference_spelling = graph.name(reference.spelling).expect(
                                    "a deferred callable-reference spelling must belong to its graph",
                                );
                                    return semantics.select_lateinit_initialized(
                                        reference_scope,
                                        reference_spelling,
                                        reference.origin,
                                        None,
                                        false,
                                        demand,
                                    );
                                }
                                Some(SigExpr::BoundCallableReference {
                                    receiver,
                                    classifier,
                                    scope: reference_scope,
                                    root,
                                    target,
                                }) => {
                                    let reference = graph.callable_selection(target).expect(
                                    "a deferred callable-reference selection must belong to its graph",
                                );
                                    let reference_spelling = graph.name(reference.spelling).expect(
                                    "a deferred callable-reference spelling must belong to its graph",
                                );
                                    let use_value = match (classifier, root) {
                                    (Some(_), Some(root)) => {
                                        let reference_scope = graph.scope(reference_scope).expect(
                                            "a qualified callable-reference scope must belong to its graph",
                                        );
                                        let root = graph.name(root).expect(
                                            "a qualified callable-reference root must belong to its graph",
                                        );
                                        semantics.callable_reference_receiver_is_value(
                                            reference_scope,
                                            root,
                                            reference_spelling,
                                        )?
                                    }
                                    (None, None) => true,
                                    (Some(_), None) | (None, Some(_)) => unreachable!(
                                        "callable-reference classifier and root must travel together"
                                    ),
                                };
                                    let selected = if use_value {
                                        receiver
                                    } else {
                                        classifier.expect("a classifier candidate must exist")
                                    };
                                    let selected = evaluate_expression(
                                        semantics, owner, selected, graph, demand, memo, computing,
                                    )?;
                                    let reference_scope = graph.scope(reference.scope).expect(
                                    "a deferred callable-reference scope must belong to its graph",
                                );
                                    return semantics.select_lateinit_initialized(
                                        reference_scope,
                                        reference_spelling,
                                        reference.origin,
                                        Some(selected),
                                        !use_value,
                                        demand,
                                    );
                                }
                                _ => {}
                            }
                        }
                        let receiver = evaluate_expression(
                            semantics, owner, receiver, graph, demand, memo, computing,
                        )?;
                        let expected = match selection.expected {
                            Some(expected) => Some(evaluate_expression(
                                semantics, owner, expected, graph, demand, memo, computing,
                            )?),
                            None => None,
                        };
                        semantics.select_member(scope, spelling, origin, receiver, expected, demand)
                    }
                    SigExpr::MemberCall {
                        receiver,
                        target,
                        arguments,
                        origin,
                    } => evaluate_member_call(
                        semantics,
                        receiver,
                        target,
                        arguments,
                        origin,
                        None,
                        ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        },
                    ),
                    SigExpr::Binary {
                        operator,
                        lhs,
                        rhs,
                        scope,
                        origin,
                    } => {
                        // Evaluate both independent operands even when the first one fails. Production
                        // semantics records source diagnostics while evaluating a dependency (for
                        // example, both eager reads in `val x = later + after`); returning after the
                        // left failure would make diagnostic completeness depend on operand order.
                        let lhs = evaluate_expression(
                            semantics, owner, lhs, graph, demand, memo, computing,
                        );
                        let rhs = evaluate_expression(
                            semantics, owner, rhs, graph, demand, memo, computing,
                        );
                        let (lhs, rhs) = match (lhs, rhs) {
                            (Ok(lhs), Ok(rhs)) => (lhs, rhs),
                            (Err(diagnostic), _) | (Ok(_), Err(diagnostic)) => {
                                return Err(diagnostic);
                            }
                        };
                        let scope = graph.scope(scope).expect(
                            "a binary signature expression must retain its declaration scope",
                        );
                        semantics.select_binary(scope, operator, origin, lhs, rhs, demand)
                    }
                    SigExpr::Invoke {
                        callee,
                        arguments,
                        scope,
                        origin,
                        later,
                    } => {
                        // A callee whose type is still being computed has no `invoke`: only a
                        // selection that commits to it is a recursive problem, so the call moves
                        // to the lower-priority alternative.
                        let callee = match evaluate_expression(
                            semantics, owner, callee, graph, demand, memo, computing,
                        ) {
                            Ok(callee) => callee,
                            Err(failure) if failure.in_progress_declaration().is_some() => {
                                match later {
                                    Some(later) => {
                                        return evaluate_expression(
                                            semantics, owner, later, graph, demand, memo, computing,
                                        );
                                    }
                                    None => return Err(failure),
                                }
                            }
                            Err(failure) => return Err(failure),
                        };
                        let probes = graph
                            .call_arguments(arguments)
                            .iter()
                            .map(|argument| {
                                argument_probe(
                                    semantics, owner, argument, graph, demand, memo, computing,
                                )
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        let scope = graph.scope(scope).expect(
                            "an invoke signature expression must retain its declaration scope",
                        );
                        // Arguments the callee cannot shape mean it has no applicable `invoke`.
                        let expectations = match (
                            semantics.invoke_argument_expectations(scope, callee, &probes),
                            later,
                        ) {
                            (Ok(expectations), _) => expectations,
                            (Err(_), Some(later)) => {
                                return evaluate_expression(
                                    semantics, owner, later, graph, demand, memo, computing,
                                );
                            }
                            (Err(diagnostic), None) => return Err(diagnostic),
                        };
                        let mut resolved_arguments = Vec::new();
                        for (index, argument) in graph.call_arguments(arguments).iter().enumerate()
                        {
                            let mut sub_evaluation = ExpressionEvaluation {
                                owner,
                                graph,
                                demand,
                                memo,
                                computing,
                            };
                            resolved_arguments.push(materialize_argument(
                                semantics,
                                argument,
                                &expectations.get(index).cloned().unwrap_or_default(),
                                &mut sub_evaluation,
                            )?);
                        }
                        match semantics.select_invoke(
                            scope,
                            origin,
                            callee,
                            &resolved_arguments,
                            demand,
                        )? {
                            InvokeSelection::Selected(result) => Ok(result),
                            InvokeSelection::Inapplicable(diagnostic) => match later {
                                Some(later) => evaluate_expression(
                                    semantics, owner, later, graph, demand, memo, computing,
                                ),
                                None => Err(diagnostic),
                            },
                        }
                    }
                    SigExpr::Function {
                        parameters,
                        result,
                        context_count,
                        has_receiver,
                        suspend,
                    } => {
                        let mut resolved_parameters = Vec::new();
                        for parameter in graph.operands(parameters).iter().copied() {
                            resolved_parameters.push(evaluate_expression(
                                semantics, owner, parameter, graph, demand, memo, computing,
                            )?);
                        }
                        semantics.enter_deferred_body(owner);
                        let result = evaluate_expression(
                            semantics, owner, result, graph, demand, memo, computing,
                        );
                        semantics.exit_deferred_body(owner);
                        let result = result?;
                        semantics.make_function_type(
                            &resolved_parameters,
                            result,
                            context_count,
                            has_receiver,
                            suspend,
                        )
                    }
                    // The literal's evaluation records which `it` this read names; an
                    // undecided read has no type yet.
                    SigExpr::ImplicitIt { parameter, .. } => evaluate_expression(
                        semantics, owner, parameter, graph, demand, memo, computing,
                    ),
                    SigExpr::ContextualParameter(declaration)
                    | SigExpr::ContextualReceiver(declaration) => {
                        Err(semantics.missing_signature_diagnostic(declaration))
                    }
                    SigExpr::ContextualFunction { .. } => materialize_function_literal(
                        semantics,
                        expression,
                        &SigCallArgumentExpectation::default(),
                        &mut ExpressionEvaluation {
                            owner,
                            graph,
                            demand,
                            memo,
                            computing,
                        },
                    ),
                    SigExpr::ScopedReceiver {
                        receiver,
                        result,
                        scope,
                    } => {
                        let receiver = evaluate_expression(
                            semantics, owner, receiver, graph, demand, memo, computing,
                        )?;
                        let scope = graph
                            .scope(scope)
                            .expect("a scoped receiver must retain its declaration scope");
                        semantics.enter_scoped_receiver(scope.owner, receiver);
                        let evaluated = evaluate_expression(
                            semantics, owner, result, graph, demand, memo, computing,
                        );
                        semantics.exit_scoped_receiver(scope.owner);
                        evaluated
                    }
                    SigExpr::Sequence { effects, result } => {
                        crate::trace_compiler!(
                            "signature",
                            "evaluate sequence effects={:?} result={result:?} result_node={:?}",
                            graph.operands(effects),
                            graph.expr(result),
                        );
                        // An effect is evaluated for the constraints it contributes, not for its
                        // own success: kotlinc infers `fun f() = run { broken(); 1 }` as `Int` and
                        // reports `broken()` from the body check. A later expression that depends
                        // on a failed effect fails on its own read of it.
                        for effect in graph.operands(effects).iter().copied() {
                            if let Err(failure) = evaluate_expression(
                                semantics, owner, effect, graph, demand, memo, computing,
                            ) {
                                // A committed read of a declaration still being inferred is a
                                // recursive-inference outcome, not an effect's own diagnostic.
                                if failure.in_progress_declaration().is_some() {
                                    return Err(failure);
                                }
                            }
                        }
                        evaluate_expression(
                            semantics, owner, result, graph, demand, memo, computing,
                        )
                    }
                    SigExpr::MutableLocalFlow { current, declared } => {
                        evaluate_expression(
                            semantics, owner, declared, graph, demand, memo, computing,
                        )?;
                        evaluate_expression(
                            semantics, owner, current, graph, demand, memo, computing,
                        )
                    }
                    SigExpr::Delegate {
                        delegate,
                        expected,
                        scope,
                        site,
                    } => {
                        let delegate = evaluate_expression(
                            semantics, owner, delegate, graph, demand, memo, computing,
                        )?;
                        let expected = expected
                            .map(|expected| {
                                evaluate_expression(
                                    semantics, owner, expected, graph, demand, memo, computing,
                                )
                            })
                            .transpose()?;
                        let site = graph
                            .delegate_site(site)
                            .expect("a delegated signature retains its graph-owned site");
                        let kind = match site.kind {
                            SignatureDelegateSiteKind::TopLevel { extension } => {
                                ResolvedSignatureDelegateSiteKind::TopLevel { extension }
                            }
                            SignatureDelegateSiteKind::Member {
                                dispatch,
                                extension,
                            } => ResolvedSignatureDelegateSiteKind::Member {
                                dispatch: evaluate_expression(
                                    semantics, owner, dispatch, graph, demand, memo, computing,
                                )?,
                                extension,
                            },
                            SignatureDelegateSiteKind::StatementLocal => {
                                ResolvedSignatureDelegateSiteKind::StatementLocal
                            }
                        };
                        let site = ResolvedSignatureDelegateSite {
                            diagnostic_owner: site.diagnostic_owner,
                            kind,
                            mutable: site.mutable,
                            dispatch_diagnostic_name: if site.dispatch_diagnostic_name.is_none() {
                                None
                            } else if site.dispatch_diagnostic_name.is_anonymous() {
                                Some(ResolvedDelegateDispatchName::Anonymous)
                            } else {
                                let name = site
                                    .dispatch_diagnostic_name
                                    .source_name()
                                    .expect("a named delegate dispatch retains its graph identity");
                                Some(ResolvedDelegateDispatchName::Source(
                                    graph
                                        .name(name)
                                        .expect("a delegate dispatch spelling belongs to its graph")
                                        .into(),
                                ))
                            },
                            by_origin: site.by_origin,
                        };
                        let scope = graph
                            .scope(scope)
                            .expect("a delegated signature must retain its declaration scope");
                        semantics.select_delegate(scope, delegate, expected, site, demand)
                    }
                    SigExpr::Join {
                        operands,
                        scope,
                        origin,
                    } => {
                        let operand_expressions = graph.operands(operands).to_vec();
                        let mut resolved_operands = Vec::new();
                        // A branch that does not resolve is that branch's own diagnostic. It must
                        // not discard the join: `val cache = if (c) ConcurrentHashMap() else
                        // Missing.create()` keeps the map, and `if (c) Missing.x else null` is
                        // `Nothing?`. ResolvedTy cannot carry an error, so a failed operand is the
                        // error type of the checker join and is simply absent from the operands
                        // that do resolve. Every operand is still evaluated, in order, so each
                        // branch reports itself.
                        let mut failed = Vec::new();
                        let mut branch_failure = None;
                        for operand in operand_expressions.iter().copied() {
                            match evaluate_expression(
                                semantics, owner, operand, graph, demand, memo, computing,
                            ) {
                                Ok(resolved) => resolved_operands.push(resolved),
                                Err(diagnostic)
                                    if diagnostic.in_progress_declaration().is_some() =>
                                {
                                    return Err(diagnostic);
                                }
                                Err(diagnostic) => {
                                    branch_failure.get_or_insert(diagnostic);
                                    failed.push(operand);
                                }
                            }
                        }
                        let scope = graph
                            .scope(scope)
                            .expect("a signature join scope must belong to its graph");
                        // A lambda that leaves its parameters untyped takes them from a
                        // sibling's function type.
                        for operand in failed {
                            let sibling = resolved_operands.first().copied();
                            let mut sub_evaluation = ExpressionEvaluation {
                                owner,
                                graph,
                                demand,
                                memo,
                                computing,
                            };
                            resolved_operands.extend(sibling.and_then(|sibling| {
                                lambda_beside_function(
                                    semantics,
                                    operand,
                                    sibling,
                                    origin,
                                    &mut sub_evaluation,
                                )
                            }));
                        }
                        if let Some(diagnostic) = branch_failure {
                            if resolved_operands.is_empty() {
                                return Err(diagnostic);
                            }
                            if resolved_operands.len() == 1
                                && resolved_operands[0].get() == Ty::Null
                            {
                                return crate::fir::ResolvedTy::new(Ty::nullable(Ty::Nothing))
                                    .map_err(|_| diagnostic);
                            }
                            return semantics.least_upper_bound(scope, origin, &resolved_operands);
                        }
                        // Conditional branches constrain return-only generic calls in either source
                        // order. First evaluate every branch freely, then re-evaluate only a branch
                        // whose result is the semantic supertype of its siblings. Supplying that
                        // narrower sibling as the ordinary call-result expectation lets the resolver's
                        // generic inference specialize `materialize<T>()`; concrete or incompatible
                        // calls remain unchanged. Iteration computes the small branch-local fixed point
                        // without adding a second inference algorithm to the graph evaluator.
                        for _ in 0..resolved_operands.len() {
                            let mut changed = false;
                            for (index, &operand) in operand_expressions.iter().enumerate() {
                                let siblings = resolved_operands
                                    .iter()
                                    .enumerate()
                                    .filter(|(other, _)| *other != index)
                                    .map(|(_, sibling)| *sibling)
                                    .collect::<Vec<_>>();
                                let Some(first_sibling) = siblings.first().copied() else {
                                    continue;
                                };
                                let sibling = if siblings.len() == 1 {
                                    first_sibling
                                } else {
                                    semantics.least_upper_bound(scope, origin, &siblings)?
                                };
                                let current = resolved_operands[index];
                                // Branches without a join yet may have one under the other's
                                // type: a lambda beside a `suspend` function becomes one. A lambda
                                // takes its inputs from the function type beside it, so a join
                                // that is no function type was made before it had them.
                                let lambda = matches!(
                                    graph.expr(operand),
                                    Some(SigExpr::ContextualFunction { .. })
                                );
                                let joined = semantics
                                    .least_upper_bound(scope, origin, &[current, sibling])
                                    .ok()
                                    .filter(|joined| {
                                        !lambda
                                            || matches!(
                                                joined.get().non_null().kind(),
                                                TyKind::Fun(_)
                                            )
                                    });
                                crate::trace_compiler!(
                                "signature",
                                "conditional constraint operand={operand:?} current={:?} sibling={:?} joined={:?}",
                                current.get(),
                                sibling.get(),
                                joined.map(|joined| joined.get()),
                            );
                                // A dependency call that left a result-only formal open
                                // (`emptyMap()`) is completed, not symbolic; its recorded
                                // selection says so and names the sibling face it takes.
                                let open =
                                    call_selection_origin(graph, operand).and_then(|origin| {
                                        semantics.open_result_expectation(scope, origin, sibling)
                                    });
                                // A `Nothing` sibling (`?: throw`, a `return` arm) is only the
                                // trivial lower constraint of the join's variable. As an
                                // expectation it would instead cap the branch's own variables at
                                // `Nothing` and override what its inputs proved.
                                if current == sibling
                                    || sibling.get() == Ty::Nothing
                                    || (!current.get().mentions_ty_param()
                                        && open.is_none()
                                        && joined.is_some_and(|joined| joined != current))
                                {
                                    continue;
                                }
                                let expectation = open.unwrap_or(sibling);
                                let mut sub_evaluation = ExpressionEvaluation {
                                    owner,
                                    graph,
                                    demand,
                                    memo,
                                    computing,
                                };
                                let rebound = match joined {
                                    None => lambda_beside_function(
                                        semantics,
                                        operand,
                                        sibling,
                                        origin,
                                        &mut sub_evaluation,
                                    ),
                                    Some(_) => None,
                                }
                                .or_else(|| {
                                    evaluate_expression_with_expected(
                                        semantics,
                                        operand,
                                        expectation,
                                        &mut sub_evaluation,
                                    )?
                                    .ok()
                                });
                                let Some(rebound) = rebound else {
                                    continue;
                                };
                                if rebound != current {
                                    resolved_operands[index] = rebound;
                                    changed = true;
                                }
                            }
                            if !changed {
                                break;
                            }
                        }
                        adapt_integer_constant_operands(
                            semantics,
                            &operand_expressions,
                            &mut resolved_operands,
                            graph,
                            memo,
                            scope,
                            origin,
                        );
                        semantics.least_upper_bound(scope, origin, &resolved_operands)
                    }
                    SigExpr::ExitUnit(last) => {
                        // A last value that fails to type is reported as the effect it is.
                        let value = evaluate_expression(
                            semantics, owner, last, graph, demand, memo, computing,
                        );
                        let value = value.unwrap_or_else(|_| {
                            ResolvedTy::new(Ty::Unit).expect("`Unit` is publishable")
                        });
                        Ok(result_settling::exit_unit_result(
                            semantics, graph, memo, last, value,
                        ))
                    }
                    SigExpr::BindingRead(value) => {
                        evaluate_expression(semantics, owner, value, graph, demand, memo, computing)
                    }
                    SigExpr::Nullable(base) => semantics.make_nullable(evaluate_expression(
                        semantics, owner, base, graph, demand, memo, computing,
                    )?),
                    SigExpr::NonNullable(base) => semantics.make_non_nullable(evaluate_expression(
                        semantics, owner, base, graph, demand, memo, computing,
                    )?),
                    SigExpr::NotNullOperator(base) => not_null_operator_result(
                        semantics,
                        evaluate_expression(
                            semantics, owner, base, graph, demand, memo, computing,
                        )?,
                    ),
                    SigExpr::CastNarrowed {
                        value,
                        target,
                        scope,
                    } => {
                        let value = evaluate_expression(
                            semantics, owner, value, graph, demand, memo, computing,
                        )?;
                        let target = evaluate_expression(
                            semantics, owner, target, graph, demand, memo, computing,
                        )?;
                        let scope = graph
                            .scope(scope)
                            .expect("a cast narrowing must retain its declaration scope");
                        semantics.narrow_successful_cast(scope, value, target)
                    }
                    SigExpr::StableNarrowed { value, narrowed } => {
                        let read = evaluate_expression(
                            semantics, owner, value, graph, demand, memo, computing,
                        )?;
                        let stable = value_selection_origin(graph, value)
                            .is_some_and(|origin| semantics.value_read_is_stable(origin));
                        if stable {
                            evaluate_expression(
                                semantics, owner, narrowed, graph, demand, memo, computing,
                            )
                        } else {
                            Ok(read)
                        }
                    }
                    SigExpr::ExpectedValue {
                        value,
                        expected,
                        scope,
                    } => {
                        let value = evaluate_expression(
                            semantics, owner, value, graph, demand, memo, computing,
                        )?;
                        let expected = evaluate_expression(
                            semantics, owner, expected, graph, demand, memo, computing,
                        )?;
                        let scope = graph
                            .scope(scope)
                            .expect("an expected value must retain its declaration scope");
                        semantics.constrain_expected_value(scope, expected, value);
                        Ok(value)
                    }
                    SigExpr::ContractNarrowed {
                        value,
                        call,
                        argument,
                        condition,
                    } => {
                        // The call statement is also a sequence effect ahead of this read, so its
                        // selection is memoized; a failed call narrows nothing and reports itself.
                        let selected = evaluate_expression(
                            semantics, owner, call, graph, demand, memo, computing,
                        )
                        .is_ok();
                        let value = evaluate_expression(
                            semantics, owner, value, graph, demand, memo, computing,
                        )?;
                        let proven = selected
                            && call_selection_origin(graph, call).is_some_and(|origin| {
                                semantics.call_proves_argument_non_null(origin, argument, condition)
                            });
                        if proven {
                            semantics.make_non_nullable(value)
                        } else {
                            Ok(value)
                        }
                    }
                    SigExpr::CompletionNarrowed {
                        value,
                        narrowed,
                        completions,
                    } => {
                        let any_diverges =
                            graph
                                .operands(completions)
                                .iter()
                                .copied()
                                .any(|completion| {
                                    evaluate_expression(
                                        semantics, owner, completion, graph, demand, memo,
                                        computing,
                                    )
                                    .is_ok_and(|ty| ty.get() == Ty::Nothing)
                                });
                        evaluate_expression(
                            semantics,
                            owner,
                            if any_diverges { narrowed } else { value },
                            graph,
                            demand,
                            memo,
                            computing,
                        )
                    }
                    SigExpr::InPlaceAssignmentNarrowed {
                        value,
                        narrowed,
                        operands,
                        operator,
                        scope,
                        origin,
                    } => {
                        let operands = graph.operands(operands);
                        let (receiver, argument, local_operator) = match operands {
                            [receiver, argument] => (*receiver, *argument, None),
                            [receiver, argument, local_operator] => {
                                (*receiver, *argument, Some(*local_operator))
                            }
                            _ => unreachable!(
                                "a compact compound assignment has two or three operands"
                            ),
                        };
                        let receiver = evaluate_expression(
                            semantics, owner, receiver, graph, demand, memo, computing,
                        );
                        let argument = evaluate_expression(
                            semantics, owner, argument, graph, demand, memo, computing,
                        );
                        let local_operator = local_operator.and_then(|operator| {
                            evaluate_expression(
                                semantics, owner, operator, graph, demand, memo, computing,
                            )
                            .ok()
                        });
                        let in_place = match (receiver, argument) {
                            (Ok(receiver), Ok(argument)) => {
                                let scope = graph.scope(scope).expect(
                                    "a compound assignment must retain its declaration scope",
                                );
                                semantics.selects_in_place_assignment(
                                    scope,
                                    operator,
                                    origin,
                                    receiver,
                                    argument,
                                    local_operator,
                                    demand,
                                )
                            }
                            _ => false,
                        };
                        evaluate_expression(
                            semantics,
                            owner,
                            if in_place { narrowed } else { value },
                            graph,
                            demand,
                            memo,
                            computing,
                        )
                    }
                    SigExpr::Substitute {
                        base,
                        substitutions,
                    } => {
                        let base = evaluate_expression(
                            semantics, owner, base, graph, demand, memo, computing,
                        )?;
                        let mut resolved_substitutions = Vec::new();
                        for substitution in graph.substitutions(substitutions) {
                            let value = evaluate_expression(
                                semantics,
                                owner,
                                substitution.value,
                                graph,
                                demand,
                                memo,
                                computing,
                            )?;
                            resolved_substitutions.push((substitution.parameter, value));
                        }
                        semantics.substitute(base, &resolved_substitutions)
                    }
                }
            };
            let ty = if depth == 1 || depth.is_multiple_of(EXPRESSION_STACK_CHECK_INTERVAL) {
                crate::wide_stack::on_wide_stack(frame)
            } else {
                frame()
            };
            computing.remove(&expression);
            if ty.is_err() {
                crate::trace_compiler!(
                    "signature",
                    "signature expression {expression:?} declined: {:?}",
                    graph.expr(expression),
                );
            }
            let ty = ty?;
            memo.insert(expression, ty);
            Ok(ty)
        }

        let mut memo = HashMap::default();
        let evaluated = evaluate_expression(
            self.semantics,
            declaration,
            result,
            graph,
            demand,
            &mut memo,
            &mut crate::fx_hash::HashSet::default(),
        )?;
        let (published, publication_changed, publication_abbreviation) =
            declaration_publication::result(self.semantics, result, graph, &memo)?;
        let declaration_result = if publication_changed {
            published
        } else {
            evaluated
        };
        let approximated = self.semantics.approximate_declaration_result(
            declaration,
            declaration_result,
            evaluated,
        )?;
        // An approximated result is a new type, which carries no abbreviation.
        let result_abbreviation = (approximated.published == declaration_result)
            .then_some(publication_abbreviation)
            .flatten();
        let parameters = self.semantics.declaration_parameters(declaration);
        if parameters.is_err() {
            crate::trace_compiler!(
                "signature",
                "declaration_parameters unavailable for {declaration:?}",
            );
        }
        Ok(ResolvedSignature {
            parameters: parameters?,
            result: approximated.published,
            inferred_body_result: approximated.inferred_body_result,
            result_abbreviation,
            declared_result_alias: None,
        })
    }

    fn recursive_inference_diagnostic(&self, declaration: DeclarationId) -> DiagnosticId {
        self.semantics.recursive_inference_diagnostic(declaration)
    }

    fn missing_signature_diagnostic(&self, declaration: DeclarationId) -> DiagnosticId {
        self.semantics.missing_signature_diagnostic(declaration)
    }
}

/// The selection origin of a call statement: the call itself, or the result of the sequence the
/// extractor wraps around a call whose arguments carry local member effects.
/// The type of a not-null operator (`!!`, `?:`, `?.`) applied to a value of type `base`, in a
/// release whose operators keep an intersection's upper type (the extractor emits the operator
/// expression only for those releases).
fn not_null_operator_result<S: SignatureSemantics>(
    semantics: &S,
    base: ResolvedTy,
) -> Result<ResolvedTy, DiagnosticId> {
    let result = base.get().non_null_keeping_intersection_bound();
    if result == base.get().definitely_non_null() {
        return semantics.make_non_nullable(base);
    }
    Ok(ResolvedTy::new(result)
        .expect("the bound of a published nullable intersection is publishable"))
}

fn value_selection_origin(graph: &SignatureGraph, expression: SigExprId) -> Option<OriginId> {
    match graph.expr(expression)? {
        SigExpr::Value(selection) => graph.value_selection(selection).map(|s| s.origin),
        _ => None,
    }
}

fn call_selection_origin(graph: &SignatureGraph, expression: SigExprId) -> Option<OriginId> {
    match graph.expr(expression)? {
        SigExpr::Call { target, .. } => graph.callable_selection(target).map(|s| s.origin),
        SigExpr::Sequence { result, .. } => call_selection_origin(graph, result),
        SigExpr::MutableLocalFlow { current, .. } => call_selection_origin(graph, current),
        _ => None,
    }
}
