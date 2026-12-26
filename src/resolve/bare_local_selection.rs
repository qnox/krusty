//! The lexical-local rungs of an unqualified call: local functions and members first, then the
//! local extensions on each implicit receiver, walked through the shared tower.

use super::*;

pub(super) enum BareLocalSelection {
    None,
    Direct(Box<LexicalCallable>),
    Extension {
        receiver: ImplicitReceiver,
        selected: Box<SelectedLocalExtension>,
    },
    Ambiguous,
}

/// A local extension ranked for one call: the declaration, and when it applies, its score with
/// the selection that score commits to.
pub(super) type LocalExtensionRanking = candidate_applicability::RankedCandidate<
    StmtId,
    (
        local_call_applicability::LocalCallRank,
        SelectedLocalExtension,
    ),
    (),
>;

/// The best of a level's applicable local extensions, or ambiguity when several tie.
pub(super) fn choose_local_extension(
    applicable: Vec<(
        (
            local_call_applicability::LocalCallRank,
            SelectedLocalExtension,
        ),
        StmtId,
    )>,
) -> LocalExtensionSelection {
    let Some(best) = applicable.iter().map(|((rank, _), _)| *rank).max() else {
        return LocalExtensionSelection::None;
    };
    let mut best = applicable
        .into_iter()
        .filter(|((rank, _), _)| *rank == best)
        .map(|((_, selected), _)| selected);
    let selected = best.next().expect("non-empty best set");
    if best.next().is_some() {
        return LocalExtensionSelection::Ambiguous;
    }
    LocalExtensionSelection::Selected(Box::new(selected))
}

/// What a bare-local candidate selects when it wins: the callable itself, or a local extension
/// on one implicit receiver.
enum BareLocalPick {
    Direct(Box<LexicalCallable>),
    Extension {
        receiver: ImplicitReceiver,
        selected: Box<SelectedLocalExtension>,
    },
}

/// The best fit of a bare-local level; several equal fits are ambiguous.
fn choose_bare_local(
    applicable: Vec<(
        (local_call_applicability::LocalCallRank, BareLocalPick),
        LexicalCallableOrigin,
    )>,
) -> BareLocalSelection {
    let best = applicable
        .iter()
        .map(|((rank, _), _)| *rank)
        .max()
        .expect("an applicable level has a candidate");
    let mut best = applicable
        .into_iter()
        .filter(|((rank, _), _)| *rank == best)
        .map(|((_, pick), _)| pick);
    let pick = best.next().expect("non-empty best set");
    if best.next().is_some() {
        return BareLocalSelection::Ambiguous;
    }
    match pick {
        BareLocalPick::Direct(selected) => BareLocalSelection::Direct(selected),
        BareLocalPick::Extension { receiver, selected } => {
            BareLocalSelection::Extension { receiver, selected }
        }
    }
}

/// The arguments of a bare call whose nearest local rung is being selected.
#[derive(Clone, Copy)]
pub(super) struct BareLocalCall<'a> {
    pub(super) args: &'a [ExprId],
    pub(super) arg_tys: Option<&'a [Ty]>,
    pub(super) argument_names: Option<&'a [Option<String>]>,
    pub(super) trailing_lambda: bool,
    pub(super) applicability_known: bool,
}

impl Checker<'_> {
    /// The local selection of a bare call, and whether it was decided before its arguments were
    /// checked: a singleton local extension takes context-dependent arguments by its declaration.
    pub(super) fn bare_local_selection(
        &self,
        scope: &CheckerScope<'_>,
        rungs: &[Vec<LexicalCallable>],
        call: BareLocalCall<'_>,
    ) -> (BareLocalSelection, bool) {
        if !call.applicability_known {
            if let Some(selection) = rungs
                .first()
                .and_then(|rung| self.singleton_local_extension(scope, rung))
            {
                return (selection, true);
            }
        }
        let selection = call.arg_tys.map_or(BareLocalSelection::None, |arg_tys| {
            self.select_bare_local_candidate(
                scope,
                rungs,
                call.args,
                arg_tys,
                call.argument_names,
                call.trailing_lambda,
            )
        });
        (selection, call.applicability_known)
    }

    /// The only local extension of the nearest rung, on the first implicit receiver that takes it.
    ///
    /// Its arguments are context-dependent (a lambda or a callable reference), so the call cannot
    /// be scored before they are checked; like a singleton direct local, it is selected by its
    /// declaration alone and its arguments are then checked against its parameters.
    pub(super) fn singleton_local_extension(
        &self,
        scope: &CheckerScope<'_>,
        rung: &[LexicalCallable],
    ) -> Option<BareLocalSelection> {
        let [callable] = rung else {
            return None;
        };
        let LexicalCallableOrigin::Local(statement) = callable.origin else {
            return None;
        };
        if callable.signature.context_count != 0
            || !matches!(self.file.stmt(statement), Stmt::LocalFun(function) if function.receiver.is_some())
        {
            return None;
        }
        self.implicit_receivers(scope)
            .into_iter()
            .find_map(|receiver| {
                let (signature, bindings) =
                    local_extension_applicability::applicable_local_extension_signature_with_bindings(
                        &self.fed_source(),
                        &callable.signature,
                        receiver.ty,
                        |actual, bound| self.generic_bound_admits(actual, bound),
                        |actual, expected| self.receiver_is_assignable(actual, expected),
                    )?;
                Some(BareLocalSelection::Extension {
                    receiver,
                    selected: Box::new(SelectedLocalExtension {
                        statement,
                        signature,
                        context_args: Vec::new(),
                        bindings,
                    }),
                })
            })
    }

    /// The local extensions of one lexical rung named by the call, each ranked for the call on
    /// `request.receiver`. A declaration whose receiver or type-argument count cannot take the
    /// call is no candidate at this level.
    pub(super) fn rank_local_extensions_in_rung(
        &self,
        scope: &CheckerScope<'_>,
        rung: &[LexicalCallable],
        request: LocalExtensionSelectionRequest<'_>,
    ) -> Vec<LocalExtensionRanking> {
        let LocalExtensionSelectionRequest {
            receiver,
            args,
            arg_tys,
            argument_names,
            trailing_lambda,
            supplied_type_arguments,
        } = request;
        let mut ranked = Vec::new();
        for callable in rung {
            let LexicalCallableOrigin::Local(statement) = callable.origin else {
                continue;
            };
            let Stmt::LocalFun(function) = self.file.stmt(statement) else {
                continue;
            };
            if supplied_type_arguments
                .is_some_and(|supplied| supplied != function.type_params.len())
            {
                continue;
            }
            let Some(signature) =
                local_extension_applicability::applicable_local_extension_signature(
                    &self.fed_source(),
                    &callable.signature,
                    receiver,
                    |actual, bound| self.generic_bound_admits(actual, bound),
                    |actual, expected| self.receiver_is_assignable(actual, expected),
                )
            else {
                continue;
            };
            let applicability = local_call_applicability::score(
                self,
                scope,
                &signature,
                args,
                arg_tys,
                argument_names,
                trailing_lambda,
            )
            .and_then(|scored| {
                let signature = scored.signature;
                let context_count = signature.context_count.min(signature.params.len());
                self.select_context_arguments(scope, &signature.params[..context_count])
                    .map(|context_args| {
                        (
                            scored.rank,
                            SelectedLocalExtension {
                                statement,
                                signature,
                                context_args,
                                bindings: scored.bindings,
                            },
                        )
                    })
                    .ok_or(candidate_applicability::ApplicabilityLevel::Inapplicable)
            })
            .map_err(|level| candidate_applicability::Inapplicable { level, detail: () });
            ranked.push(candidate_applicability::RankedCandidate {
                candidate: statement,
                applicability,
            });
        }
        ranked
    }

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
            let direct = rung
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
                        .map(|_| (scored.rank, BareLocalPick::Direct(Box::new(candidate.clone()))))
                        .ok_or(candidate_applicability::ApplicabilityLevel::Inapplicable)
                    })
                    .map_err(|level| candidate_applicability::Inapplicable { level, detail: () });
                    candidate_applicability::RankedCandidate {
                        candidate: candidate.origin,
                        applicability,
                    }
                });
            if let Some(applicable) = tower.level(direct) {
                return choose_bare_local(applicable);
            }

            for receiver in self.implicit_receivers(scope) {
                let extensions = self
                    .rank_local_extensions_in_rung(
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
                    )
                    .into_iter()
                    .map(|ranked| candidate_applicability::RankedCandidate {
                        candidate: LexicalCallableOrigin::Local(ranked.candidate),
                        applicability: ranked.applicability.map(|(rank, selected)| {
                            (
                                rank,
                                BareLocalPick::Extension {
                                    receiver,
                                    selected: Box::new(selected),
                                },
                            )
                        }),
                    });
                if let Some(applicable) = tower.level(extensions) {
                    return choose_bare_local(applicable);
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
