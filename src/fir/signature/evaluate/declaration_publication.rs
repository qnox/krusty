//! Declaration-owned result recovery from an evaluated compact signature graph.

use super::{
    call_abbreviations, not_null_operator_result, result_abbreviation, AbbreviatedOperand,
    CallResultSite, DiagnosticId, HashMap, ResolvedTy, ResolvedTypeAbbreviations, SigExpr,
    SigExprId, SignatureGraph, SignatureSemantics,
};

/// Recover the declaration-owned type of a mutable local without changing ordinary flow
/// evaluation. The compact graph retains the exact initializer identity; joins combine those
/// checked declaration values through the same semantic LUB operation as expressions.
pub(super) fn result<S: SignatureSemantics>(
    semantics: &S,
    expression: SigExprId,
    graph: &SignatureGraph,
    memo: &HashMap<SigExprId, ResolvedTy>,
) -> Result<(ResolvedTy, bool, Option<ResolvedTypeAbbreviations>), DiagnosticId> {
    let current = *memo
        .get(&expression)
        .expect("the signature result must be evaluated before publication");
    Ok(recover(semantics, expression, graph, memo)?.unwrap_or((
        current,
        false,
        result_abbreviation(semantics, graph, expression, memo),
    )))
}

/// Recover one completely evaluated publication subtree. Ordinary signature evaluation may
/// deliberately recover a join from an untypeable operand without memoizing that operand. Such a
/// partial subtree carries no sound declaration-publication evidence: keep the already-evaluated
/// ordinary result transactionally instead of publishing evidence from only the surviving sides.
fn recover<S: SignatureSemantics>(
    semantics: &S,
    expression: SigExprId,
    graph: &SignatureGraph,
    memo: &HashMap<SigExprId, ResolvedTy>,
) -> Result<Option<(ResolvedTy, bool, Option<ResolvedTypeAbbreviations>)>, DiagnosticId> {
    let Some(&current) = memo.get(&expression) else {
        return Ok(None);
    };
    match graph.expr(expression) {
        Some(SigExpr::Call {
            target,
            arguments,
            qualified,
        }) => {
            let selection = graph
                .callable_selection(target)
                .expect("a publication call retains its selected-call coordinate");
            let scope = graph
                .scope(selection.scope)
                .expect("a publication call retains its signature scope");
            let mut published_arguments = Vec::new();
            let mut operands = Vec::new();
            for argument in graph.call_arguments(arguments) {
                let Some(&ordinary) = memo.get(&argument.value) else {
                    return Ok(None);
                };
                let Some((published, _, abbreviations)) =
                    recover(semantics, argument.value, graph, memo)?
                else {
                    return Ok(None);
                };
                published_arguments.push((ordinary, published));
                operands.push(Some(AbbreviatedOperand {
                    ty: published,
                    abbreviations,
                    lambda_result: false,
                }));
            }
            // A syntactically qualified call remains a `SigExpr::Call` until scope-tower binding.
            // When its root won as a value, ordinary evaluation already evaluated this exact
            // receiver and selected a member call. Reuse that memoized decision here; an absent
            // memo entry means the root won as a namespace, so there is no receiver to publish.
            let mut receiver_operand = None;
            let published_receiver = match qualified
                .and_then(|coordinate| graph.qualified_call_coordinate(coordinate))
                .map(|coordinate| coordinate.receiver)
            {
                Some(receiver) if memo.contains_key(&receiver) => {
                    let ordinary = memo[&receiver];
                    let Some((published, _, abbreviations)) =
                        recover(semantics, receiver, graph, memo)?
                    else {
                        return Ok(None);
                    };
                    receiver_operand = Some(AbbreviatedOperand {
                        ty: published,
                        abbreviations,
                        lambda_result: false,
                    });
                    Some((ordinary, published))
                }
                Some(_) | None => None,
            };
            let Some(published) = semantics.call_result_publication(
                scope,
                selection.origin,
                published_receiver,
                &published_arguments,
            )?
            else {
                return Ok(Some((
                    current,
                    false,
                    result_abbreviation(semantics, graph, expression, memo),
                )));
            };
            Ok(Some((
                published,
                published != current,
                call_abbreviations(
                    semantics,
                    graph,
                    selection.origin,
                    selection.type_arguments,
                    &CallResultSite {
                        published: Some(published),
                        result: Some(published),
                        receiver: receiver_operand,
                        arguments: operands,
                    },
                ),
            )))
        }
        Some(SigExpr::MemberCall {
            receiver,
            target,
            arguments,
            origin,
        }) => {
            let selection = graph
                .member_selection(target)
                .expect("a publication member call retains its selected-call coordinate");
            let scope = graph
                .scope(selection.scope)
                .expect("a publication member call retains its signature scope");
            let Some(&ordinary_receiver) = memo.get(&receiver) else {
                return Ok(None);
            };
            let Some((published_receiver, _, receiver_abbreviations)) =
                recover(semantics, receiver, graph, memo)?
            else {
                return Ok(None);
            };
            let mut published_arguments = Vec::new();
            let mut operands = Vec::new();
            for argument in graph.call_arguments(arguments) {
                let Some(&ordinary) = memo.get(&argument.value) else {
                    return Ok(None);
                };
                let Some((published, _, abbreviations)) =
                    recover(semantics, argument.value, graph, memo)?
                else {
                    return Ok(None);
                };
                published_arguments.push((ordinary, published));
                operands.push(Some(AbbreviatedOperand {
                    ty: published,
                    abbreviations,
                    lambda_result: false,
                }));
            }
            let Some(published) = semantics.call_result_publication(
                scope,
                origin,
                Some((ordinary_receiver, published_receiver)),
                &published_arguments,
            )?
            else {
                return Ok(Some((
                    current,
                    false,
                    result_abbreviation(semantics, graph, expression, memo),
                )));
            };
            Ok(Some((
                published,
                published != current,
                call_abbreviations(
                    semantics,
                    graph,
                    origin,
                    selection.type_arguments,
                    &CallResultSite {
                        published: None,
                        result: Some(published),
                        receiver: Some(AbbreviatedOperand {
                            ty: published_receiver,
                            abbreviations: receiver_abbreviations,
                            lambda_result: false,
                        }),
                        arguments: operands,
                    },
                ),
            )))
        }
        Some(SigExpr::Member {
            receiver,
            lookup,
            origin,
        }) => {
            let selection = graph
                .member_selection(lookup)
                .expect("a publication member read retains its selected-member coordinate");
            let scope = graph
                .scope(selection.scope)
                .expect("a publication member read retains its signature scope");
            let Some(&ordinary_receiver) = memo.get(&receiver) else {
                return Ok(None);
            };
            let Some((published_receiver, _, receiver_abbreviations)) =
                recover(semantics, receiver, graph, memo)?
            else {
                return Ok(None);
            };
            let Some(published) = semantics.call_result_publication(
                scope,
                origin,
                Some((ordinary_receiver, published_receiver)),
                &[],
            )?
            else {
                return Ok(Some((
                    current,
                    false,
                    result_abbreviation(semantics, graph, expression, memo),
                )));
            };
            Ok(Some((
                published,
                published != current,
                semantics.call_result_abbreviations(
                    origin,
                    &[],
                    &CallResultSite {
                        published: None,
                        result: Some(published),
                        receiver: Some(AbbreviatedOperand {
                            ty: published_receiver,
                            abbreviations: receiver_abbreviations,
                            lambda_result: false,
                        }),
                        arguments: Vec::new(),
                    },
                ),
            )))
        }
        Some(SigExpr::MutableLocalFlow { declared, .. }) => {
            let Some(&published) = memo.get(&declared) else {
                return Ok(None);
            };
            Ok(Some((
                published,
                true,
                result_abbreviation(semantics, graph, declared, memo),
            )))
        }
        Some(SigExpr::Sequence { result, .. })
        | Some(SigExpr::ScopedReceiver { result, .. })
        | Some(SigExpr::BindingRead(result)) => recover(semantics, result, graph, memo),
        Some(SigExpr::Join {
            operands,
            scope,
            origin,
        }) => {
            let operands = graph.operands(operands);
            let mut publication = Vec::with_capacity(operands.len());
            let mut abbreviations = Vec::with_capacity(operands.len());
            let mut changed = false;
            for &operand in operands {
                let Some((ty, operand_changed, abbreviation)) =
                    recover(semantics, operand, graph, memo)?
                else {
                    return Ok(None);
                };
                publication.push(ty);
                abbreviations.push(abbreviation);
                changed |= operand_changed;
            }
            if !changed {
                return Ok(Some((
                    current,
                    false,
                    result_abbreviation(semantics, graph, expression, memo),
                )));
            }
            let scope = graph
                .scope(scope)
                .expect("a publication join retains its signature scope");
            let result = semantics.least_upper_bound(scope, origin, &publication)?;
            let abbreviation = publication
                .iter()
                .position(|operand| *operand == result)
                .and_then(|index| abbreviations[index].clone());
            Ok(Some((result, true, abbreviation)))
        }
        Some(SigExpr::Nullable(base)) => {
            let Some((published, changed, abbreviation)) = recover(semantics, base, graph, memo)?
            else {
                return Ok(None);
            };
            if changed {
                semantics
                    .make_nullable(published)
                    .map(|ty| Some((ty, true, abbreviation)))
            } else {
                Ok(Some((current, false, abbreviation)))
            }
        }
        Some(SigExpr::NonNullable(base)) => {
            let Some((published, changed, abbreviation)) = recover(semantics, base, graph, memo)?
            else {
                return Ok(None);
            };
            if changed {
                semantics
                    .make_non_nullable(published)
                    .map(|ty| Some((ty, true, abbreviation)))
            } else {
                Ok(Some((current, false, abbreviation)))
            }
        }
        Some(SigExpr::NotNullOperator(base)) => {
            let Some((published, changed, abbreviation)) = recover(semantics, base, graph, memo)?
            else {
                return Ok(None);
            };
            if changed {
                not_null_operator_result(semantics, published)
                    .map(|ty| Some((ty, true, abbreviation)))
            } else {
                Ok(Some((current, false, abbreviation)))
            }
        }
        _ => Ok(Some((
            current,
            false,
            result_abbreviation(semantics, graph, expression, memo),
        ))),
    }
}
