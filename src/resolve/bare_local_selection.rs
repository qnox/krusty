//! The lexical-local candidates of an unqualified call. Local functions and lexical members are
//! their own levels ahead of every implicit receiver. A local extension is not: it belongs to the
//! implicit receiver it extends, behind that receiver's members and ahead of its other extensions,
//! so the receiver walk asks for it one receiver at a time.

use super::*;

pub(super) enum BareLocalSelection {
    None,
    Direct(Box<LexicalCallable>),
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

/// The best fit of a bare-local level; several equal fits are ambiguous.
fn choose_bare_local(
    applicable: Vec<(
        (
            local_call_applicability::LocalCallRank,
            Box<LexicalCallable>,
        ),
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
    let selected = best.next().expect("non-empty best set");
    if best.next().is_some() {
        return BareLocalSelection::Ambiguous;
    }
    BareLocalSelection::Direct(selected)
}

impl Checker<'_> {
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
                        .map(|_| (scored.rank, Box::new(candidate.clone())))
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

    /// Whether a lexical declaration of `name` claims a bare call before any implicit receiver: a
    /// value it can invoke, a local function without a receiver, or a lexical member. A local
    /// extension claims nothing on its own.
    pub(super) fn lexical_callable_precedes_receivers(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        arguments: &[ExprId],
    ) -> bool {
        (self.local_value_claims_call(scope, name)
            && self.local_function_value_accepts_literal_arguments(scope, name, arguments))
            || self
                .lookup_lexical_callable_overload_rungs(scope, name)
                .iter()
                .flatten()
                .any(|candidate| !self.is_local_extension(candidate))
    }

    pub(super) fn is_local_extension(&self, candidate: &LexicalCallable) -> bool {
        matches!(candidate.origin, LexicalCallableOrigin::Local(statement)
            if matches!(self.file.stmt(statement), Stmt::LocalFun(function) if function.receiver.is_some()))
    }

    /// The local-extension level of one implicit receiver in a bare call's receiver walk: the
    /// nearest block whose extensions apply to `implicit`. `None` leaves the call to the levels
    /// that follow.
    pub(super) fn implicit_local_extension_call(
        &mut self,
        scope: &CheckerScope<'_>,
        CallArgs {
            call,
            args,
            arg_tys,
        }: CallArgs<'_>,
        (callee, name): (ExprId, &str),
        implicit: ImplicitReceiver,
    ) -> Option<Ty> {
        let argument_names = self.file.call_arg_names.get(&call.0).cloned();
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let selection = self.select_local_extension_candidate(
            scope,
            name,
            LocalExtensionSelectionRequest {
                receiver: implicit.ty,
                args,
                arg_tys,
                argument_names: argument_names.as_deref(),
                trailing_lambda,
                supplied_type_arguments: self
                    .file
                    .call_type_args
                    .get(&call.0)
                    .map(|syntax| syntax.arguments.len())
                    .filter(|count| *count > 0),
            },
        );
        let SelectedLocalExtension {
            statement,
            signature,
            context_args,
            bindings,
        } = match selection {
            LocalExtensionSelection::None => return None,
            LocalExtensionSelection::Ambiguous => {
                if !self.call_already_has_argument_diagnostic(call, args) {
                    self.diags
                        .error(self.span(call), INAPPLICABLE_OVERLOAD_PREFIX.to_string());
                }
                return Some(Ty::Error);
            }
            LocalExtensionSelection::Selected(selected) => *selected,
        };
        let type_arguments =
            local_call_applicability::bound_local_type_arguments(&signature, &bindings);
        let context_count = signature.context_count.min(signature.params.len());
        let Some(slots) = self.check_local_call_arguments(
            scope,
            call,
            LocalArguments {
                args,
                names: argument_names.as_deref(),
                trailing_lambda,
            },
            &signature,
            context_count,
            name,
        ) else {
            return Some(signature.ret);
        };
        if argument_names.is_some() || trailing_lambda || slots.contains(&None) {
            let Some(value_defaults) = self.require_value_parameter_defaults(
                call,
                &signature.param_defaults,
                context_count,
                slots.len(),
            ) else {
                return Some(Ty::Error);
            };
            if !self.commit_selected_argument_slots(call, slots, value_defaults) {
                return Some(Ty::Error);
            }
        }
        self.clear_retained_member_extension_rejection(call);
        self.implicit_receiver_selections
            .insert(callee, self.implicit_receiver_selection(implicit));
        self.mark_extension_receiver_used(call, implicit);
        self.mark_context_extension_receiver_used(scope, call, &context_args);
        let ret = signature.ret;
        self.mark_local_function_call(
            scope,
            call,
            ResolvedLocalFunctionCall {
                stmt_id: statement,
                sig: signature,
                provided_arg_count: args.len(),
                context_args,
                receiver: Some(callee),
                type_arguments,
            },
        );
        Some(ret)
    }
}
