//! The typealias abbreviations an evaluated compact-signature expression's type carries.

use super::*;

/// The abbreviation an evaluated expression's type carries. Like kotlinc's abbreviation type
/// attribute it originates at a constructor call through a typealias and survives the operations
/// that keep the classifier: nullability changes, a sequence's result, and a join whose result is
/// exactly one of its operands' types (the first such operand's abbreviation, as kotlinc's common
/// supertype keeps the first of equal types; `if (c) Cargo() else null` is a new nullable type and
/// carries none).
pub(super) fn result_abbreviation<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    expression: SigExprId,
    memo: &HashMap<SigExprId, ResolvedTy>,
) -> Option<ResolvedTypeAbbreviations> {
    match graph.expr(expression)? {
        SigExpr::Call { target, .. } => {
            let selection = graph.callable_selection(target)?;
            let receiver = match graph.expr(expression)? {
                SigExpr::Call { qualified, .. } => qualified
                    .and_then(|coordinate| graph.qualified_call_coordinate(coordinate))
                    .map(|coordinate| coordinate.receiver),
                _ => None,
            };
            call_abbreviations(
                semantics,
                graph,
                selection.origin,
                selection.type_arguments,
                &evaluated_site(semantics, graph, expression, receiver, memo),
            )
        }
        SigExpr::Value(selection) => semantics.call_result_abbreviations(
            graph.value_selection(selection)?.origin,
            &[],
            &CallResultSite::default(),
        ),
        SigExpr::Member {
            origin, receiver, ..
        } => semantics.call_result_abbreviations(
            origin,
            &[],
            &evaluated_site(semantics, graph, expression, Some(receiver), memo),
        ),
        SigExpr::MemberCall {
            origin,
            receiver,
            target,
            ..
        } => {
            let selection = graph.member_selection(target)?;
            call_abbreviations(
                semantics,
                graph,
                origin,
                selection.type_arguments,
                &evaluated_site(semantics, graph, expression, Some(receiver), memo),
            )
        }
        SigExpr::Parameter { declaration, index } => {
            semantics.declared_parameter_abbreviations(declaration, index)
        }
        // A lambda's function type carries its written parameters' abbreviations in their places
        // and its result's in the result's place.
        SigExpr::Function {
            parameters, result, ..
        }
        | SigExpr::ContextualFunction {
            parameters, result, ..
        } => {
            let crate::types::TyKind::Fun(function) = memo.get(&expression)?.get().kind() else {
                return None;
            };
            if function.suspend {
                return None;
            }
            let parameters = graph.operands(parameters);
            // An implicit `it` has an operand its function type may not take.
            let written = if parameters.len() == function.params.len() {
                parameters
            } else {
                Default::default()
            };
            let places = written
                .iter()
                .copied()
                .enumerate()
                .chain([(function.params.len(), result)]);
            let mut abbreviations = Vec::new();
            for (index, part) in places {
                let index = u32::try_from(index).ok()?;
                if let Some(part) = result_abbreviation(semantics, graph, part, memo) {
                    abbreviations.extend(part.below(index).iter().cloned());
                }
            }
            ResolvedTypeAbbreviations::new(abbreviations)
        }
        SigExpr::ClassLiteral {
            classifier: Some(classifier),
            ..
        } => {
            fn selected_type_abbreviation<S: SignatureSemantics>(
                semantics: &S,
                graph: &SignatureGraph,
                expression: SigExprId,
            ) -> Option<ResolvedTypeAbbreviation> {
                match graph.expr(expression)? {
                    SigExpr::Type { origin, .. } | SigExpr::RuntimeTypeOperand { origin, .. } => {
                        semantics.type_result_abbreviation(origin)
                    }
                    SigExpr::Nullable(base)
                    | SigExpr::NonNullable(base)
                    | SigExpr::NotNullOperator(base) => {
                        selected_type_abbreviation(semantics, graph, base)
                    }
                    _ => None,
                }
            }

            selected_type_abbreviation(semantics, graph, classifier)
                .map(|abbreviation| ResolvedTypeAbbreviations::from(abbreviation).below(0))
        }
        // A written type is the value of an `as` cast: its type carries the alias it was spelled
        // through.
        SigExpr::Type { origin, .. } | SigExpr::RuntimeTypeOperand { origin, .. } => {
            let root = semantics.type_result_abbreviation(origin);
            // A written application's arguments are expressions of their own, and one spelled
            // through an alias abbreviates its place in the result (`List<Handler>`). An alias use
            // takes its arguments from the alias's formals, whose places are not the written ones.
            let nested: Vec<_> = if root.is_some() {
                Vec::new()
            } else {
                graph
                    .written_type_application_arguments(expression)
                    .into_iter()
                    .flatten()
                    .filter_map(|(argument, index)| {
                        let abbreviations = result_abbreviation(semantics, graph, argument, memo)?;
                        Some(
                            abbreviations
                                .below(index)
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>(),
                        )
                    })
                    .flatten()
                    .collect()
            };
            ResolvedTypeAbbreviations::with_parameter_names(
                root.into_iter().chain(nested),
                memo.get(&expression).and_then(|ty| {
                    semantics.type_result_parameter_names(graph, expression, ty.get())
                }),
            )
        }
        SigExpr::Sequence { result, .. } | SigExpr::BindingRead(result) => {
            result_abbreviation(semantics, graph, result, memo)
        }
        SigExpr::MutableLocalFlow { declared, .. } => {
            result_abbreviation(semantics, graph, declared, memo)
        }
        SigExpr::Nullable(base) | SigExpr::NonNullable(base) | SigExpr::NotNullOperator(base) => {
            result_abbreviation(semantics, graph, base, memo)
        }
        SigExpr::Join { operands, .. } => {
            let joined = memo.get(&expression)?;
            graph
                .operands(operands)
                .iter()
                .copied()
                .find(|operand| memo.get(operand) == Some(joined))
                .and_then(|operand| result_abbreviation(semantics, graph, operand, memo))
        }
        _ => None,
    }
}

/// The abbreviations a call's result carries (see
/// [`SelectedResultPublicationSemantics::call_result_abbreviations`]): the alias the call itself
/// constructs, and each written type argument that was spelled through an alias, where the
/// declaration's result mentions that type parameter. kotlinc's substituted result keeps the
/// abbreviation of the argument where it lands (`mutableListOf<Names>()` is a `MutableList` of
/// abbreviated `Names`).
pub(super) fn call_abbreviations<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    origin: OriginId,
    type_arguments: OperandRange,
    site: &CallResultSite,
) -> Option<ResolvedTypeAbbreviations> {
    let written: Vec<_> = graph
        .operands(type_arguments)
        .iter()
        .map(|&argument| type_argument_abbreviation(semantics, graph, argument))
        .collect();
    semantics.call_result_abbreviations(origin, &written, site)
}

/// The site of the call `expression` as ordinary evaluation typed it.
fn evaluated_site<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    expression: SigExprId,
    receiver: Option<SigExprId>,
    memo: &HashMap<SigExprId, ResolvedTy>,
) -> CallResultSite {
    let operand = |operand: SigExprId| {
        Some(AbbreviatedOperand {
            ty: *memo.get(&operand)?,
            abbreviations: result_abbreviation(semantics, graph, operand, memo),
            lambda_result: false,
        })
    };
    let arguments = match graph.expr(expression) {
        Some(SigExpr::Call { arguments, .. } | SigExpr::MemberCall { arguments, .. }) => graph
            .call_arguments(arguments)
            .iter()
            .map(|argument| {
                operand(argument.value)
                    .or_else(|| lambda_result_operand(semantics, graph, argument.value, memo))
            })
            .collect(),
        _ => Vec::new(),
    };
    CallResultSite {
        published: None,
        result: memo.get(&expression).copied(),
        receiver: receiver.and_then(operand),
        arguments,
    }
}

/// The alias a written type argument was spelled through.
fn type_argument_abbreviation<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    argument: SigExprId,
) -> Option<ResolvedTypeAbbreviation> {
    match graph.expr(argument)? {
        SigExpr::Type { origin, .. } | SigExpr::RuntimeTypeOperand { origin, .. } => {
            semantics.type_result_abbreviation(origin)
        }
        _ => None,
    }
}

/// A lambda argument is typed against its parameter, not on its own: what it contributes is the
/// value its body yields.
pub(super) fn lambda_result_operand<S: SignatureSemantics>(
    semantics: &S,
    graph: &SignatureGraph,
    argument: SigExprId,
    memo: &HashMap<SigExprId, ResolvedTy>,
) -> Option<AbbreviatedOperand> {
    let (SigExpr::Function { result, .. } | SigExpr::ContextualFunction { result, .. }) =
        graph.expr(argument)?
    else {
        return None;
    };
    Some(AbbreviatedOperand {
        ty: *memo.get(&result)?,
        abbreviations: result_abbreviation(semantics, graph, result, memo),
        lambda_result: true,
    })
}
