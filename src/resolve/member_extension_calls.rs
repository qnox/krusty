//! Checking a call against the member extensions of the implicit receivers: selecting one, recording
//! its type arguments and dispatch receiver, and reporting the level's rejections only when no
//! later tower level can answer the call.

use super::member_extension_selection::{
    MemberExtensionFunctionSelection, MemberExtensionSearch, MemberExtensionSelection,
    RejectedMemberExtensions,
};
use super::*;

/// The nearest inapplicable member-extension family for one call.
///
/// The checker owns it for the walk that is resolving that call. A later tower level that selects
/// the call drops the family before it re-checks arguments, and [`Checker::checking_call`] drops
/// it again when the walk ends. It is reported from the existing "every later level declined"
/// boundary, the same point that finishes a deferred lexical invoke.
pub(super) struct RetainedMemberExtensionRejection {
    receiver: Ty,
    candidates: Vec<crate::libraries::FunctionInfo>,
}

/// Inapplicable member extensions retained while their calls are still in the tower, keyed by call.
pub(super) type RetainedMemberExtensions =
    crate::fx_hash::HashMap<ExprId, RetainedMemberExtensionRejection>;

impl Checker<'_> {
    pub(super) fn check_member_extension_function_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        extension_receiver: Ty,
        name: &str,
        result: CallResultConstraint,
        inference_bindings: Option<&crate::symbol_resolver::GSigBinds>,
    ) -> Option<Ty> {
        self.check_member_extension_function_call_mode(
            scope,
            call_args,
            extension_receiver,
            name,
            MemberExtensionSearch {
                kinds: MemberExtensionSelection::All,
                receivers: None,
                rejections: RejectedMemberExtensions::YieldToApplicableExtension,
                result,
                inference_bindings,
            },
        )
    }

    /// Select a zero-value-argument member extension for compact signature evaluation.
    ///
    /// The compact graph has semantic argument types but deliberately no parser `ExprId`s. A
    /// zero-argument call needs none, so it can use the complete ordinary member-extension
    /// candidate collector, context binding, priority, and overload selector without retaining or
    /// fabricating syntax identities.
    pub(super) fn check_member_extension_function_call_mode(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        extension_receiver: Ty,
        name: &str,
        search: MemberExtensionSearch<'_>,
    ) -> Option<Ty> {
        let MemberExtensionSearch {
            kinds: selection,
            receivers,
            rejections: rejected,
            result: result_constraint,
            inference_bindings,
        } = search;
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        let arg_names = self.file.call_arg_names.get(&call.0).cloned();
        let explicit_type_args = self
            .file
            .call_type_args
            .get(&call.0)
            .map(|syntax| syntax.arguments.clone())
            .unwrap_or_default()
            .iter()
            .map(|argument| self.type_ref_ty(scope, argument))
            .collect::<Vec<_>>();
        let request = MemberExtensionFunctionCall {
            extension_receiver,
            result_constraint,
            name,
            args,
            arg_tys,
            arg_names: arg_names.as_deref(),
            explicit_type_args: &explicit_type_args,
            trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
            inference_bindings,
        };
        // `recv(args)` is the `invoke` convention and therefore admits only `operator`
        // declarations. Keep that language rule at the invoke boundary instead of storing a mode
        // in the general member-extension request: explicit `recv.invoke(args)` and every other
        // member-extension consumer must continue to see ordinary declarations.
        let selected = match receivers {
            Some(receivers) => {
                self.member_extension_function_with_receivers(scope, receivers, request, selection)
            }
            None => self.member_extension_function(scope, request, selection),
        };
        match selected {
            MemberExtensionFunctionSelection::Selected(candidate) => {
                // A selected member extension answers the call, so an earlier inapplicable family
                // must not be reported when this check is revisited.
                self.clear_retained_member_extension_rejection(call);
                let mut candidate = *candidate;
                let callee = self.call_callee_name_span(call);
                self.settle_member_extension_result(scope, &mut candidate, callee);
                for &(parameter, source) in &candidate.argument_parameters {
                    let (Some(&expected), Some(&actual)) =
                        (candidate.visible_params.get(parameter), arg_tys.get(source))
                    else {
                        continue;
                    };
                    if let Some(coerced) =
                        self.unit_coerced_lambda_type(args[source], expected, actual)
                    {
                        self.set(args[source], coerced);
                    }
                }
                if candidate.visibility != Visibility::Public {
                    self.reject_function_if_inaccessible(
                        &candidate.diagnostic_candidate,
                        candidate.owner,
                        self.call_callee_name_span(call),
                    );
                }
                let mut validation_params = candidate.visible_params.clone();
                if let Some(vararg) = candidate.call_sig.vararg_index {
                    if let Some(element) = validation_params.get_mut(vararg) {
                        *element = Ty::array(*element);
                    }
                }
                if !self.expect_selected_call_args(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys,
                    },
                    SelectedParameters::new(
                        CalleeDeclaration::Signature(CalleeSignature {
                            name,
                            params: &validation_params,
                            call_sig: &candidate.call_sig,
                            context_count: 0,
                            ret: candidate.ret,
                        }),
                        &validation_params,
                        &validation_params,
                        None,
                    ),
                    &candidate.call_sig,
                    None,
                ) {
                    return Some(Ty::Error);
                }
                self.constrain_postponed_receiver(
                    candidate.extension_receiver,
                    extension_receiver,
                    self.call_callee_name_span(call),
                );
                // Dispatch opcode is a fact of the selected OWNER, not of where its declaration was
                // loaded from. Query the same federated type shape used during selection so a member
                // extension inherited from a dependency interface cannot silently become invokevirtual.
                let interface = self
                    .resolver()
                    .classifier(candidate.owner)
                    .is_some_and(|shape| shape.is_interface());
                let dispatch_receiver =
                    self.implicit_receiver_selection(candidate.dispatch_receiver);
                let result = self.commit_member_extension_type_arguments(
                    call,
                    &explicit_type_args,
                    &mut candidate,
                );
                self.narrow_member_extension_receiver(call, &candidate);
                self.resolved_calls
                    .insert(call, candidate.resolved_call(dispatch_receiver, interface));
                self.mark_extension_receiver_used(call, candidate.dispatch_receiver);
                Some(result)
            }
            MemberExtensionFunctionSelection::None(rejections)
                if !rejections.call_candidates.is_empty() =>
            {
                let yield_to_later =
                    rejected == RejectedMemberExtensions::YieldToApplicableExtension;
                // A report-mode probe that follows a yield must not diagnose yet: top-level
                // declarations and the rest of the tower are still ahead of it.
                if yield_to_later || self.member_extension_rejection_is_deferred(call) {
                    if yield_to_later {
                        let extension_answers = self
                            .select_extension_rung(
                                scope,
                                call_args,
                                extension_receiver,
                                &explicit_type_args,
                                result_constraint.expected(),
                                &self.stable_receiver_callables(extension_receiver, name),
                            )
                            .selection
                            .is_some();
                        if extension_answers {
                            self.clear_retained_member_extension_rejection(call);
                        } else if self.member_extension_yield_reaches_enclosing_levels(call) {
                            // The nearest inapplicable family. A later receiver's family does not
                            // replace it; the tower reports this one only if nothing later applies.
                            self.retain_nearest_member_extension_rejection(
                                call,
                                extension_receiver,
                                rejections.call_candidates,
                            );
                        } else {
                            // `receiver.name(args)` already tried that receiver's members. An
                            // inapplicable member must not replace this extension: kotlinc still
                            // selects it and reports its argument or context error.
                            return self.report_single_mapped_candidate_type_errors(
                                scope,
                                CallArgs {
                                    call,
                                    args,
                                    arg_tys,
                                },
                                name,
                                CallConstraints {
                                    type_args: &explicit_type_args,
                                    receiver: extension_receiver,
                                    expected: result_constraint.expected(),
                                },
                                &rejections.call_candidates,
                            );
                        }
                    }
                    None
                } else {
                    self.report_single_mapped_candidate_type_errors(
                        scope,
                        CallArgs {
                            call,
                            args,
                            arg_tys,
                        },
                        name,
                        CallConstraints {
                            type_args: &explicit_type_args,
                            receiver: extension_receiver,
                            expected: result_constraint.expected(),
                        },
                        &rejections.call_candidates,
                    )
                }
            }
            MemberExtensionFunctionSelection::None(rejections) => self
                .report_single_mapped_candidate_type_errors(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys,
                    },
                    name,
                    CallConstraints {
                        type_args: &explicit_type_args,
                        receiver: extension_receiver,
                        expected: result_constraint.expected(),
                    },
                    &rejections.call_candidates,
                ),
            MemberExtensionFunctionSelection::Ambiguous(candidates) => {
                let message = Self::ambiguous_candidates_message(
                    name,
                    candidates
                        .iter()
                        .map(|candidate| &candidate.diagnostic_candidate),
                );
                self.diags
                    .report_error(self.call_callee_name_span(call), message);
                Some(Ty::Error)
            }
        }
    }

    /// Report the member extension retained while the tower continued, now that every later level
    /// has declined. Argument types come from this check, not from the moment the family was retained.
    pub(super) fn report_retained_member_extension_rejection(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let retained = self.take_retained_member_extension_rejection(call_args.call)?;
        let type_args = self.resolved_explicit_type_args(scope, call_args.call);
        self.report_single_mapped_candidate_type_errors(
            scope,
            call_args,
            name,
            CallConstraints {
                type_args: &type_args,
                receiver: retained.receiver,
                expected,
            },
            &retained.candidates,
        )
    }

    fn member_extension_rejection_is_deferred(&self, call: ExprId) -> bool {
        self.retained_member_extensions.contains_key(&call)
    }

    /// A bare `name(args)` keeps walking enclosing receivers after this level. An explicit
    /// `receiver.name(args)` does not: its members were already tried, and this extension stays
    /// the candidate kotlinc selects when no later extension applies.
    fn member_extension_yield_reaches_enclosing_levels(&self, call: ExprId) -> bool {
        let Expr::Call { callee, .. } = self.file.expr(call) else {
            return false;
        };
        matches!(self.file.expr(*callee), Expr::Name(_))
    }

    fn retain_nearest_member_extension_rejection(
        &mut self,
        call: ExprId,
        receiver: Ty,
        candidates: Vec<crate::libraries::FunctionInfo>,
    ) {
        // The nearest inapplicable family. A later receiver's family does not replace it.
        self.retained_member_extensions
            .entry(call)
            .or_insert(RetainedMemberExtensionRejection {
                receiver,
                candidates,
            });
    }

    /// The call has an answer, or its walk has ended. A later re-check must not treat the yielded
    /// family as still deferred.
    pub(super) fn clear_retained_member_extension_rejection(&mut self, call: ExprId) {
        self.retained_member_extensions.remove(&call);
    }

    fn take_retained_member_extension_rejection(
        &mut self,
        call: ExprId,
    ) -> Option<RetainedMemberExtensionRejection> {
        self.retained_member_extensions.remove(&call)
    }
}
