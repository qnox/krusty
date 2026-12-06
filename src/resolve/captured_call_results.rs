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

/// A SAM conversion's converted function declares its parameters, so a capture among them reads
/// as its bound; see `Ty::approximate_lambda_captures`.
pub(super) fn approximate_sam_conversions(
    conversions: HashMap<ExprId, ResolvedSamConversion>,
) -> HashMap<ExprId, ResolvedSamConversion> {
    conversions
        .into_iter()
        .map(|(expression, mut conversion)| {
            let signature = &mut conversion.signature;
            for parameter in &mut signature.params {
                *parameter = parameter.approximate_lambda_captures();
            }
            signature.ret = signature.ret.approximate_lambda_captures();
            (expression, conversion)
        })
        .collect()
}

/// The published type of every expression: a lambda or callable reference declares its
/// parameters, so a capture among them reads as its bound, and any other value reads its captures
/// through their projections.
pub(super) fn approximate_expression_types(file: &File, types: Vec<Ty>) -> Vec<Ty> {
    types
        .into_iter()
        .enumerate()
        .map(|(index, ty)| match file.expr(ExprId(index as u32)) {
            Expr::Lambda { .. } | Expr::CallableRef { .. } => ty.approximate_lambda_captures(),
            _ => ty.approximate_captures(),
        })
        .collect()
}

/// A callable reference declares its parameters like a lambda, so a capture among them reads as
/// its bound.
pub(super) fn approximate_reference_types(types: HashMap<ExprId, Ty>) -> HashMap<ExprId, Ty> {
    types
        .into_iter()
        .map(|(expression, ty)| (expression, ty.approximate_lambda_captures()))
        .collect()
}

impl Checker<'_> {
    /// A call completes before its consumer reads it: kotlinc approximates a captured type its
    /// result mentions, so a capture never leaves the call that introduced it. A property read
    /// keeps the capture, which is how two members of one receiver share it. A result checked
    /// against an expectation naming a capture is that capture's to relate: `mc.addAll(
    /// arrayListOf())` solves `arrayListOf`'s variable to the capture.
    pub(super) fn completed_call_result(&mut self, e: ExprId, t: Ty, expected: Option<Ty>) -> Ty {
        if matches!(
            self.file.expr(e),
            Expr::Call { .. } | Expr::SafeCall { args: Some(_), .. }
        ) && t.mentions_capture()
            && !expected.is_some_and(|expected| expected.mentions_capture())
        {
            let approximated = t.approximate_result_captures_with(&|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(self, classifier, index)
            });
            self.set(e, approximated)
        } else {
            t
        }
    }
}
