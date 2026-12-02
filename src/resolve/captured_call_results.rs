//! Publication of a selected call's result once the captures its solution left in it are
//! approximated.

use super::*;

impl ResolvedCall {
    /// The result a call publishes: a capture its solution left in it reads as `approximate`.
    pub(super) fn map_result(&mut self, approximate: &dyn Fn(Ty) -> Ty) {
        let approximate_ret = |ret: &mut Ty| {
            if ret.mentions_capture() {
                *ret = approximate(*ret);
            }
        };
        match self {
            Self::Member(member) => {
                approximate_ret(&mut member.ret);
                approximate_ret(&mut member.member.ret);
            }
            Self::TopLevel(call) => approximate_ret(&mut call.callable.ret),
            Self::Companion(member) => approximate_ret(&mut member.ret),
            Self::Extension(call) => approximate_ret(&mut call.callable.ret),
            Self::MemberExtension { ret, .. } => approximate_ret(ret),
            Self::LocalFunction(_) => {}
        }
    }
}

impl Checker<'_> {
    /// Each selected call's recorded result with the captures its solution left in it
    /// approximated as a call's expression type is, so the two agree at publication.
    pub(super) fn approximate_selected_call_results(&mut self) {
        let mut calls = std::mem::take(&mut self.resolved_calls);
        let approximate = |ty: Ty| {
            ty.approximate_result_captures_with(&|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(&*self, classifier, index)
            })
        };
        for call in calls.values_mut() {
            call.map_result(&approximate);
        }
        self.resolved_calls = calls;
    }
}
