//! Whether a SAM conversion's converted type applies an intersection type as an argument.
//!
//! A conversion is recorded while the call that contains it still has unsolved type variables, so
//! its recorded signature cannot see the intersection a variable later solves to. The call
//! completes with every formal solved; this applies those solutions to each converted argument's
//! declared formal and records the one fact the backend needs, instead of letting it rediscover
//! the argument types.

use super::*;

impl Checker<'_> {
    pub(super) fn record_intersection_sam_arguments(
        &mut self,
        call: ExprId,
        signature: &crate::libraries::GenericSig,
        call_sig: &CallSig,
    ) {
        let Some(selected) = self.selected_generic_calls.get(&call) else {
            return;
        };
        let Expr::Call { args, .. } = self.file.expr(call) else {
            return;
        };
        let args = args.clone();
        // A formal inferred to an intersection is solved to it here; the call's published type
        // arguments approximate it to a denotable bound.
        let bindings = signature
            .formals
            .iter()
            .enumerate()
            .filter_map(|(ordinal, formal)| {
                let solution = match selected.intersections.get(&ordinal) {
                    Some(intersection) => Ty::intersection(&intersection.parts),
                    None => (*selected.arguments().get(ordinal)?)?,
                };
                Some((formal.as_str().to_string(), solution))
            })
            .collect::<HashMap<String, Ty>>();
        let names = self.file.call_arg_names.get(&call.0).cloned();
        let declared = self.sam_argument_expected_types(
            call,
            &args,
            names.as_deref(),
            &signature.params,
            call_sig,
        );
        let mut flagged = Vec::new();
        for (argument, declared) in args.into_iter().zip(declared) {
            if declared
                .non_null()
                .substitute_erased(&bindings)
                .type_args()
                .iter()
                .any(|argument| mentions_intersection(*argument))
            {
                flagged.push(argument);
            }
        }
        if let Some(selected) = self.selected_generic_calls.get_mut(&call) {
            selected.intersection_sam_arguments = flagged;
        }
    }
}

/// The conversions of a finished check: the converted signatures read captures through their
/// bounds, and a conversion a completed call recorded as applying an intersection says so.
pub(in crate::resolve) fn completed(
    conversions: selected_external_members::SelectionTable<ExprId, ResolvedSamConversion>,
    calls: &HashMap<ExprId, intersection_inference::SelectedGenericCall>,
) -> HashMap<ExprId, ResolvedSamConversion> {
    let mut conversions =
        captured_call_results::approximate_sam_conversions(conversions.into_entries());
    for argument in calls
        .values()
        .flat_map(|call| call.intersection_sam_arguments.iter())
    {
        if let Some(conversion) = conversions.get_mut(argument) {
            conversion.signature.intersection_argument = true;
        }
    }
    conversions
}

/// Whether an intersection occurs in a type argument, including inside its own arguments.
fn mentions_intersection(ty: Ty) -> bool {
    let ty = ty.non_null();
    matches!(ty.kind(), TyKind::Intersection(_))
        || ty
            .type_args()
            .iter()
            .any(|argument| mentions_intersection(*argument))
}
