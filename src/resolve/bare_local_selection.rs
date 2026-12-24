//! The lexical-local rungs of an unqualified call: local functions and members first, then the
//! local extensions on each implicit receiver, walked through the shared tower.

use super::*;

pub(super) enum BareLocalSelection {
    None,
    Direct(LexicalCallable),
    Extension {
        receiver: ImplicitReceiver,
        selected: SelectedLocalExtension,
    },
    Ambiguous,
}

impl Checker<'_> {
    pub(super) fn select_bare_local_candidate(
        &self,
        scope: &CheckerScope<'_>,
        rungs: &[Vec<LexicalCallable>],
        args: &[ExprId],
        arg_tys: &[Ty],
        argument_names: Option<&[Option<String>]>,
        trailing_lambda: bool,
    ) -> BareLocalSelection {
        let mut tower = candidate_applicability::Tower::new();
        for rung in rungs {
            let ranked = rung
                .iter()
                .filter(|candidate| match candidate.origin {
                    LexicalCallableOrigin::Local(statement) => {
                        matches!(self.file.stmt(statement), Stmt::LocalFun(function) if function.receiver.is_none())
                    }
                    LexicalCallableOrigin::Member { .. } => true,
                })
                .map(|candidate| {
                    let signature = &candidate.signature;
                    let applicability = local_call_applicability::score(
                        self,
                        scope,
                        signature,
                        args,
                        arg_tys,
                        argument_names,
                        trailing_lambda,
                    )
                    .and_then(|scored| {
                        let context_count =
                            scored.signature.context_count.min(scored.signature.params.len());
                        self.select_context_arguments(
                            scope,
                            &scored.signature.params[..context_count],
                        )
                        .map(|_| scored.rank)
                        .ok_or(candidate_applicability::ApplicabilityLevel::Inapplicable)
                    })
                    .map_err(|level| candidate_applicability::Inapplicable { level, detail: () });
                    candidate_applicability::RankedCandidate {
                        candidate: candidate.clone(),
                        applicability,
                    }
                });
            if let Some(applicable) = tower.level(ranked) {
                let best = applicable
                    .iter()
                    .map(|(score, _)| *score)
                    .max()
                    .expect("an applicable level has a candidate");
                let mut selected = applicable
                    .into_iter()
                    .filter(|(score, _)| *score == best)
                    .map(|(_, candidate)| candidate);
                let candidate = selected.next().expect("non-empty best set");
                return if selected.next().is_some() {
                    BareLocalSelection::Ambiguous
                } else {
                    BareLocalSelection::Direct(candidate)
                };
            }

            for receiver in self.implicit_receivers(scope) {
                match self.select_local_extension_candidate_in_rung(
                    scope,
                    rung,
                    LocalExtensionSelectionRequest {
                        receiver: receiver.ty,
                        args,
                        arg_tys,
                        argument_names,
                        trailing_lambda,
                        supplied_type_arguments: None,
                    },
                ) {
                    LocalExtensionSelection::None => {}
                    LocalExtensionSelection::Ambiguous => {
                        return BareLocalSelection::Ambiguous;
                    }
                    LocalExtensionSelection::Selected(selected) => {
                        return BareLocalSelection::Extension {
                            receiver,
                            selected: *selected,
                        };
                    }
                }
            }
        }
        crate::trace_compiler!(
            "resolve",
            "bare local selection inapplicable: {:?}",
            tower
                .into_best_inapplicable()
                .map(|group| (group.level, group.candidates.len()))
        );
        BareLocalSelection::None
    }
}
