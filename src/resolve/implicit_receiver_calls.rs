//! Selection and terminal diagnostic ownership for bare calls through implicit receivers.
//!
//! Each receiver rung retains the normalized declarations it actually considered. If every later
//! rung declines, diagnostics consume that exact family; they never repeat provider lookup after
//! selection has failed.

use super::*;
use crate::types::TyKind;

pub(super) struct ReceiverCallRejections {
    receiver: Ty,
    candidates: Vec<crate::libraries::FunctionInfo>,
    mapping_failure: Option<MemberMappingFailure>,
    unseen: Option<UnseenMember>,
}

/// A fitting member the site cannot see. The call names it only when no later rung resolves, and
/// then ahead of every declaration that does not fit.
struct UnseenMember {
    member: Box<crate::symbol_resolver::ResolvedMember>,
    receiver: ImplicitReceiver,
}

impl ReceiverCallRejections {
    pub(super) fn type_rejected_candidates(&self) -> &[crate::libraries::FunctionInfo] {
        if self.has_mapping_failure() {
            &[]
        } else {
            &self.candidates
        }
    }

    pub(super) fn has_mapping_failure(&self) -> bool {
        self.mapping_failure.is_some()
    }
}

/// Keep the rejections of the first rung that had any, except that a hidden member outlives them.
fn retain_rejections(
    retained: &mut Option<ReceiverCallRejections>,
    rejected: ReceiverCallRejections,
) {
    let displaces =
        |held: &ReceiverCallRejections| held.unseen.is_none() && rejected.unseen.is_some();
    if retained.as_ref().is_none_or(displaces) {
        *retained = Some(rejected);
    }
}

/// The class a constructor header is still initializing, as the last rung of a bare call.
pub(super) struct UnavailableCallRung<'a> {
    pub(super) receivers: &'a [ImplicitReceiver],
    pub(super) expected: Option<Ty>,
    pub(super) span: Span,
}

impl Checker<'_> {
    /// Select the class under construction once no other rung or callable form applied, so the
    /// selection is reported as an instance access before the super call.
    pub(super) fn call_unavailable_receiver(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        (callee, name): (ExprId, &str),
        rung: UnavailableCallRung<'_>,
        retained: &mut Option<ReceiverCallRejections>,
    ) -> Option<Ty> {
        // kotlinc ranks a receiver that is not available yet above a candidate whose arguments do
        // not map, and below one that maps but has the wrong types: that candidate gives the
        // diagnostic.
        if retained
            .as_ref()
            .is_some_and(|rejected| !rejected.type_rejected_candidates().is_empty())
        {
            return None;
        }
        for receiver in rung.receivers.iter().copied() {
            if let Some(ret) = self.this_member_call_ret(
                scope,
                call_args,
                MemberCallTowerRung::implicit(receiver),
                name,
                rung.expected,
                retained,
            ) {
                return Some(ret);
            }
            match self.record_implicit_callable_property_read(scope, callee, name, receiver) {
                Ok(Some(ty)) => {
                    if let Some(ret) = self.record_invoke_or_report(
                        scope,
                        call_args,
                        callee,
                        ty,
                        rung.span,
                        CallResultConstraint::direct(rung.expected),
                    ) {
                        return Some(ret);
                    }
                }
                Ok(None) => {}
                Err(()) => return Some(Ty::Error),
            }
        }
        None
    }

    /// Commit the call to the hidden member a receiver rung retained, reporting the access.
    pub(super) fn commit_unseen_member_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        retained: &mut Option<ReceiverCallRejections>,
    ) -> Option<Ty> {
        let unseen = retained.as_mut()?.unseen.take()?;
        let ret = self.commit_inaccessible_member_call(scope, call, args, *unseen.member);
        self.mark_implicit_receiver_selection(call, unseen.receiver);
        Some(ret)
    }

    pub(super) fn report_rejected_implicit_receiver_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        expected: Option<Ty>,
        rejected: ReceiverCallRejections,
    ) -> Ty {
        let type_args = self.resolved_explicit_type_args(scope, call_args.call);
        self.report_inapplicable_receiver_candidates(
            scope,
            call_args,
            name,
            CallConstraints {
                type_args: &type_args,
                receiver: rejected.receiver,
                expected,
            },
            &rejected.candidates,
        );
        Ty::Error
    }

    pub(super) fn this_member_call_ret(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        tower_rung: MemberCallTowerRung,
        name: &str,
        expected: Option<Ty>,
        retained: &mut Option<ReceiverCallRejections>,
    ) -> Option<Ty> {
        let receiver = tower_rung
            .receiver
            .expect("this-member selection requires an implicit-receiver rung");
        let receiver = self.implicit_intersection_call_view(receiver, name);
        let tower_rung = MemberCallTowerRung {
            receiver: Some(receiver),
            ..tower_rung
        };
        let CallArgs { call, args, .. } = call_args;
        let rt = self.apply_postponed_call_bindings(receiver.ty);
        let type_args = self.resolved_explicit_type_args(scope, call);
        // A platform type `T!` is usable as `T` for member calls, as on an explicit receiver.
        let member_receiver = match rt.kind() {
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => inner,
            _ => rt,
        };
        let mut unseen = None;
        let (rung, rejected_candidates, mut member_mapping_failure) = if member_receiver
            == Ty::String
            || matches!(
                member_receiver.kind(),
                TyKind::Obj(..) | TyKind::TyParam(..) | TyKind::Var(..)
            ) {
            match self.record_member_call_with_slots(
                scope,
                call,
                (rt, name),
                args,
                tower_rung,
                expected,
            ) {
                MemberSlotCall::Resolved(ret) => {
                    self.mark_implicit_receiver_selection(call, receiver);
                    return Some(ret);
                }
                MemberSlotCall::Ambiguous | MemberSlotCall::Rejected => {
                    return Some(Ty::Error);
                }
                MemberSlotCall::ExtensionRung {
                    extension,
                    member_mapping_failure: failure,
                    rejected_candidates: candidates,
                    inaccessible_member,
                } => {
                    unseen = inaccessible_member.map(|member| UnseenMember { member, receiver });
                    (extension, candidates, failure.map(|failure| *failure))
                }
            }
        } else {
            let callables = self.stable_receiver_callables(rt, name);
            let rejected = callables.functions().to_vec();
            (
                self.select_extension_rung(scope, call_args, rt, &type_args, expected, &callables),
                rejected,
                None,
            )
        };
        if rung.selection.is_none() {
            if member_mapping_failure.is_none() {
                member_mapping_failure = rung
                    .mapping
                    .unanimous_failure()
                    .map(|(failure, candidate)| MemberMappingFailure { failure, candidate });
            }
            if !rejected_candidates.is_empty() || unseen.is_some() {
                retain_rejections(
                    retained,
                    ReceiverCallRejections {
                        receiver: rt,
                        candidates: rejected_candidates,
                        mapping_failure: member_mapping_failure,
                        unseen,
                    },
                );
            }
            return None;
        }
        let ret = self.record_extension_selection(
            scope,
            call_args,
            name,
            CallConstraints {
                type_args: &type_args,
                receiver: rt,
                expected,
            },
            rung,
        );
        if let Some(ret) = ret {
            self.mark_implicit_receiver_selection(call, receiver);
            return Some(ret);
        }
        if !rejected_candidates.is_empty() || unseen.is_some() {
            retain_rejections(
                retained,
                ReceiverCallRejections {
                    receiver: rt,
                    candidates: rejected_candidates,
                    mapping_failure: member_mapping_failure,
                    unseen,
                },
            );
        }
        None
    }
}
