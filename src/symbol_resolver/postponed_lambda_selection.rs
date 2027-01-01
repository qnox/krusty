//! A lambda literal's result in overload selection.
//!
//! Kotlin decides applicability and most-specific selection without analyzing lambda bodies, so a
//! lambda's checked result takes part only where the specification lets it. The rule is the same
//! whatever argument form a family is compared in, a shared positional mapping or each
//! declaration's own, so both selectors run it from here.

use super::*;
use crate::types::TyKind;

/// Whether a lambda literal's checked result is still postponed or already takes part.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LambdaResults {
    Postponed,
    Checked,
}

/// Select among `candidates` the way Kotlin treats a lambda literal's result, whatever the
/// argument form the family is compared in. Kotlin decides applicability and most-specific
/// selection without analyzing lambda bodies, so a lambda literal's result first takes part only
/// as a postponed probe. The checked result refines a tie only where the specification's
/// lambda-return-type refinement applies ([`lambda_result_refines`]); every other tie is an
/// ambiguity, and a unique most specific candidate keeps its own result expectation for the
/// lambda. Under `+EagerLambdaAnalysis` (`eager_lambda_results`) the checked result instead takes
/// part in applicability.
///
/// `args` are the call's arguments in the positions `lambda_parameter` reads: it returns the
/// parameter a candidate (by index) takes at an argument position. `select` chooses among the
/// candidates at the given indices and answers in those indices.
pub(super) fn select_with_postponed_lambda_results(
    candidates: &[&FunctionInfo],
    args: &[CallArgKind],
    eager_lambda_results: bool,
    lambda_parameter: impl Fn(usize, usize) -> Option<Ty>,
    select: impl Fn(&[usize], LambdaResults) -> CandidateSelectionWithTies<usize>,
) -> CandidateSelectionWithTies<usize> {
    let all = (0..candidates.len()).collect::<Vec<_>>();
    if eager_lambda_results
        || args
            .iter()
            .all(|argument| argument.with_postponed_lambda_result().ty() == argument.ty())
    {
        return select(&all, LambdaResults::Checked);
    }
    let mut tied = match select(&all, LambdaResults::Postponed) {
        CandidateSelectionWithTies::Ambiguous(tied) => tied,
        CandidateSelectionWithTies::Selected(selected) => {
            // The selection is proven only when the lambda's checked result fits the selected
            // candidate. Otherwise it stays with the body check, which reports the lambda
            // against that candidate.
            return match select(&[selected], LambdaResults::Checked) {
                CandidateSelectionWithTies::Selected(_) => {
                    CandidateSelectionWithTies::Selected(selected)
                }
                _ => CandidateSelectionWithTies::None,
            };
        }
        CandidateSelectionWithTies::None => return CandidateSelectionWithTies::None,
    };
    tied.sort_unstable();
    tied.dedup();
    if !lambda_result_refines(candidates, &tied, args, &lambda_parameter) {
        return CandidateSelectionWithTies::Ambiguous(tied);
    }
    match select(&tied, LambdaResults::Checked) {
        CandidateSelectionWithTies::Ambiguous(refined) => {
            // A refined tie prefers the candidates not annotated for refinement.
            let plain = refined
                .iter()
                .copied()
                .filter(|&candidate| !refines_by_lambda_result(candidates[candidate]))
                .collect::<Vec<_>>();
            match plain.as_slice() {
                [selected] => CandidateSelectionWithTies::Selected(*selected),
                [] => CandidateSelectionWithTies::Ambiguous(refined),
                _ => CandidateSelectionWithTies::Ambiguous(plain),
            }
        }
        decided => decided,
    }
}

pub(crate) fn refines_by_lambda_result(candidate: &FunctionInfo) -> bool {
    candidate
        .callable
        .annotations
        .contains(&crate::types::type_name(
            "kotlin/OverloadResolutionByLambdaReturnType",
        ))
}

/// Provisional selection when `tied` candidates are overloaded under
/// `@OverloadResolutionByLambdaReturnType` and agree on the single lambda literal's inputs:
/// contextualize that lambda with an open result variable so its body can supply the refining type.
pub(crate) fn provisional_lambda_result_refinement(
    tied: &[FunctionInfo],
    args: &[CallArgKind],
    type_arguments: &[Ty],
) -> Option<(FunctionInfo, Vec<Ty>)> {
    if tied.len() < 2 {
        return None;
    }
    let candidate_refs: Vec<&FunctionInfo> = tied.iter().collect();
    let indices: Vec<usize> = (0..tied.len()).collect();
    let specialized: Vec<Vec<Ty>> = tied
        .iter()
        .map(|candidate| super::specialized_function_params(candidate, args, type_arguments))
        .collect();
    let refines = lambda_result_refines(&candidate_refs, &indices, args, &|candidate, arg| {
        let candidate_info = tied.get(candidate)?;
        specialized
            .get(candidate)?
            .get(candidate_info.context_count + arg)
            .copied()
    });
    if !refines {
        return None;
    }
    let lambda = args
        .iter()
        .position(|argument| argument.is_lambda_literal())?;
    let selected = tied.first()?.clone();
    let mut value_parameters = specialized.first()?.get(selected.context_count..)?.to_vec();
    let slot = value_parameters.get_mut(lambda)?;
    let TyKind::Fun(signature) = slot.non_null().kind() else {
        return None;
    };
    let open_result = Ty::ty_param(
        "\0sig:lambda-result-refinement",
        Ty::nullable(Ty::obj("kotlin/Any")),
    );
    *slot = signature.with_components(signature.params.clone(), open_result);
    Some((selected, value_parameters))
}

/// Whether a most-specific tie may be refined by its lambda's checked result: some tied candidate
/// is `@OverloadResolutionByLambdaReturnType`, the call has exactly one lambda literal, and every
/// tied candidate's parameter for it is a function type with the same inputs.
fn lambda_result_refines(
    candidates: &[&FunctionInfo],
    tied: &[usize],
    args: &[CallArgKind],
    lambda_parameter: &impl Fn(usize, usize) -> Option<Ty>,
) -> bool {
    let mut lambdas = args
        .iter()
        .enumerate()
        .filter(|(_, argument)| argument.is_lambda_literal())
        .map(|(position, _)| position);
    let (Some(lambda), None) = (lambdas.next(), lambdas.next()) else {
        return false;
    };
    let inputs: Vec<Option<LambdaInputs>> = tied
        .iter()
        .map(|&candidate| lambda_inputs(lambda_parameter(candidate, lambda)?))
        .collect();
    tied.iter()
        .any(|&candidate| refines_by_lambda_result(candidates[candidate]))
        && same_lambda_inputs(&inputs)
}

/// What a lambda's function type fixes before its body is analyzed: parameters, context count,
/// receiver and suspendness.
pub(crate) type LambdaInputs = (Vec<Ty>, usize, bool, bool);

pub(crate) fn lambda_inputs(parameter: Ty) -> Option<LambdaInputs> {
    match parameter.non_null().kind() {
        TyKind::Fun(signature) => Some((
            signature.params.clone(),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        )),
        _ => None,
    }
}

/// Whether tied candidates take their lambda with identical inputs, the shared condition of
/// refining a tie by the lambda's result.
pub(crate) fn same_lambda_inputs(inputs: &[Option<LambdaInputs>]) -> bool {
    inputs
        .split_first()
        .is_some_and(|(first, others)| first.is_some() && others.iter().all(|other| other == first))
}
